#include "mz_texture_bridge.h"

#include <flutter/flutter_engine.h>
#include <flutter/method_channel.h>
#include <flutter/standard_method_codec.h>
#include <flutter_plugin_registrar.h>
#include <flutter_texture_registrar.h>
#include <flutter_windows.h>
#include <windows.h>

#include <cstdint>
#include <cstring>
#include <map>
#include <memory>
#include <mutex>
#include <new>
#include <optional>
#include <string>
#include <utility>

namespace {

// Must match `MzFfiFrameInfo` in crates/mz-ffi/src/c_api.rs.
struct MzFfiFrameInfo {
  uint32_t width;
  uint32_t height;
  uint32_t seq;
  size_t bytes;
};

using CopyLatestRgbaFn = int32_t (*)(const uint8_t* session_id_ptr,
                                     size_t session_id_len,
                                     uint8_t* dst_ptr,
                                     size_t dst_len,
                                     MzFfiFrameInfo* info);

// Resolves the Rust FFI C ABI symbol: MZ_FFI_LIB_PATH first, then the
// executable directory, then the default library search path.
CopyLatestRgbaFn ResolveCopyFn() {
  static std::mutex resolve_mutex;
  static CopyLatestRgbaFn fn = nullptr;
  static bool warned = false;
  std::lock_guard<std::mutex> guard(resolve_mutex);
  if (fn != nullptr) {
    return fn;
  }
  auto try_load = [](const std::wstring& path) {
    if (fn != nullptr || path.empty()) {
      return;
    }
    HMODULE module = LoadLibraryW(path.c_str());
    if (module == nullptr) {
      return;
    }
    FARPROC proc = GetProcAddress(module, "mz_ffi_copy_latest_rgba");
    if (proc == nullptr) {
      FreeLibrary(module);
      return;
    }
    fn = reinterpret_cast<CopyLatestRgbaFn>(proc);
  };
  wchar_t env_path[32768];
  DWORD env_len = GetEnvironmentVariableW(L"MZ_FFI_LIB_PATH", env_path, 32768);
  if (env_len > 0 && env_len < 32768) {
    try_load(std::wstring(env_path, env_len));
  }
  if (fn == nullptr) {
    wchar_t exe_path[32768];
    DWORD len = GetModuleFileNameW(nullptr, exe_path, 32768);
    if (len > 0 && len < 32768) {
      std::wstring exe(exe_path, len);
      const size_t slash = exe.find_last_of(L"\\/");
      if (slash != std::wstring::npos) {
        try_load(exe.substr(0, slash + 1) + L"mz_ffi.dll");
      }
    }
  }
  if (fn == nullptr) {
    try_load(L"mz_ffi.dll");
  }
  if (fn == nullptr && !warned) {
    warned = true;
    OutputDebugStringW(
        L"mz_texture_bridge: mz_ffi_copy_latest_rgba not available; "
        L"platform texture disabled.\n");
  }
  return fn;
}

struct FrameTexture {
  std::string session_id;
  std::mutex mutex;
  std::unique_ptr<uint8_t[]> buffer;
  size_t capacity = 0;
  uint32_t width = 0;
  uint32_t height = 0;
  uint32_t seq = 0;
  bool has_frame = false;
  uint8_t transparent[4] = {0, 0, 0, 0};
  FlutterDesktopPixelBuffer descriptor = {};
};

const FlutterDesktopPixelBuffer* CopyPixelBufferCallback(size_t width,
                                                         size_t height,
                                                         void* user_data) {
  (void)width;
  (void)height;
  auto* texture = static_cast<FrameTexture*>(user_data);
  if (texture == nullptr) {
    return nullptr;
  }
  CopyLatestRgbaFn copy_fn = ResolveCopyFn();
  std::lock_guard<std::mutex> guard(texture->mutex);
  bool copied = false;
  if (copy_fn != nullptr) {
    for (int attempt = 0; attempt < 2; ++attempt) {
      MzFfiFrameInfo info;
      std::memset(&info, 0, sizeof(info));
      int32_t rc = copy_fn(
          reinterpret_cast<const uint8_t*>(texture->session_id.data()),
          texture->session_id.size(), texture->buffer.get(), texture->capacity,
          &info);
      if (rc == 0) {
        texture->width = info.width;
        texture->height = info.height;
        texture->seq = info.seq;
        texture->has_frame = true;
        copied = true;
        break;
      }
      if (rc == -2 && info.bytes > texture->capacity) {
        std::unique_ptr<uint8_t[]> grown(
            new (std::nothrow) uint8_t[info.bytes]);
        if (!grown) {
          break;
        }
        texture->buffer = std::move(grown);
        texture->capacity = info.bytes;
        continue;
      }
      break;
    }
  }
  if (copied && texture->buffer && texture->width > 0 && texture->height > 0) {
    texture->descriptor.buffer = texture->buffer.get();
    texture->descriptor.width = texture->width;
    texture->descriptor.height = texture->height;
  } else if (texture->has_frame && texture->buffer) {
    // Reuse the previous frame when pulling fails to avoid flicker.
    texture->descriptor.buffer = texture->buffer.get();
    texture->descriptor.width = texture->width;
    texture->descriptor.height = texture->height;
  } else {
    // No RGBA frame yet: return a transparent 1x1 placeholder until markFrame.
    texture->descriptor.buffer = texture->transparent;
    texture->descriptor.width = 1;
    texture->descriptor.height = 1;
  }
  texture->descriptor.release_callback = nullptr;
  texture->descriptor.release_context = nullptr;
  return &texture->descriptor;
}

class TextureBridge {
 public:
  static TextureBridge* Instance() {
    static TextureBridge* instance = new TextureBridge();
    return instance;
  }

  void Register(flutter::FlutterEngine* engine) {
    if (registered_ || engine == nullptr) {
      return;
    }
    FlutterDesktopPluginRegistrarRef plugin_registrar =
        engine->GetRegistrarForPlugin("MzTextureBridge");
    if (plugin_registrar == nullptr) {
      return;
    }
    registrar_ = FlutterDesktopRegistrarGetTextureRegistrar(plugin_registrar);
    if (registrar_ == nullptr) {
      return;
    }
    channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
        engine->messenger(), "catclaw/texture",
        &flutter::StandardMethodCodec::GetInstance());
    channel_->SetMethodCallHandler(
        [](const flutter::MethodCall<flutter::EncodableValue>& call,
           std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
               result) {
          TextureBridge::Instance()->HandleCall(call, std::move(result));
        });
    registered_ = true;
  }

 private:
  static bool LookupString(const flutter::EncodableValue* args,
                           const char* key, std::string* out) {
    if (args == nullptr) {
      return false;
    }
    const auto* map = std::get_if<flutter::EncodableMap>(args);
    if (map == nullptr) {
      return false;
    }
    auto it = map->find(flutter::EncodableValue(std::string(key)));
    if (it == map->end()) {
      return false;
    }
    const auto* value = std::get_if<std::string>(&it->second);
    if (value == nullptr) {
      return false;
    }
    *out = *value;
    return true;
  }

  static bool LookupInt64(const flutter::EncodableValue* args, const char* key,
                          int64_t* out) {
    if (args == nullptr) {
      return false;
    }
    const auto* map = std::get_if<flutter::EncodableMap>(args);
    if (map == nullptr) {
      return false;
    }
    auto it = map->find(flutter::EncodableValue(std::string(key)));
    if (it == map->end()) {
      return false;
    }
    std::optional<int64_t> value = it->second.TryGetLongValue();
    if (!value.has_value()) {
      return false;
    }
    *out = value.value();
    return true;
  }

  void HandleCall(
      const flutter::MethodCall<flutter::EncodableValue>& call,
      std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result) {
    const std::string& method = call.method_name();
    const flutter::EncodableValue* args = call.arguments();
    if (method == "registerTexture") {
      std::string session_id;
      if (!LookupString(args, "sessionId", &session_id) || session_id.empty()) {
        result->Error("bad-args", "sessionId is required");
        return;
      }
      auto* texture = new (std::nothrow) FrameTexture();
      if (texture == nullptr) {
        result->Error("register-failed", "failed to allocate texture state");
        return;
      }
      texture->session_id = session_id;
      FlutterDesktopTextureInfo info = {};
      info.type = kFlutterDesktopPixelBufferTexture;
      info.pixel_buffer_config.callback = &CopyPixelBufferCallback;
      info.pixel_buffer_config.user_data = texture;
      int64_t texture_id = FlutterDesktopTextureRegistrarRegisterExternalTexture(
          registrar_, &info);
      if (texture_id == 0) {
        delete texture;
        result->Error("register-failed", "failed to register texture");
        return;
      }
      textures_.emplace(texture_id, texture);
      result->Success(flutter::EncodableValue(texture_id));
      return;
    }
    if (method == "markFrame") {
      int64_t texture_id = 0;
      if (!LookupInt64(args, "textureId", &texture_id)) {
        result->Error("bad-args", "textureId is invalid");
        return;
      }
      if (textures_.find(texture_id) != textures_.end()) {
        FlutterDesktopTextureRegistrarMarkExternalTextureFrameAvailable(
            registrar_, texture_id);
      }
      result->Success();
      return;
    }
    if (method == "unregisterTexture") {
      int64_t texture_id = 0;
      if (!LookupInt64(args, "textureId", &texture_id)) {
        result->Error("bad-args", "textureId is invalid");
        return;
      }
      auto it = textures_.find(texture_id);
      if (it != textures_.end()) {
        FrameTexture* texture = it->second;
        textures_.erase(it);
        FlutterDesktopTextureRegistrarUnregisterExternalTexture(
            registrar_, texture_id,
            [](void* context) {
              delete static_cast<FrameTexture*>(context);
            },
            texture);
      }
      result->Success();
      return;
    }
    result->NotImplemented();
  }

  bool registered_ = false;
  FlutterDesktopTextureRegistrarRef registrar_ = nullptr;
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> channel_;
  std::map<int64_t, FrameTexture*> textures_;
};

}  // namespace

void RegisterMzTextureBridge(flutter::FlutterEngine* engine) {
  TextureBridge::Instance()->Register(engine);
}
