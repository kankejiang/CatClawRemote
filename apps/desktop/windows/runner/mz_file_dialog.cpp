#include "mz_file_dialog.h"

#include <windows.h>
#include <commdlg.h>

#include <flutter/flutter_engine.h>
#include <flutter/method_channel.h>
#include <flutter/standard_method_codec.h>

#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <utility>

namespace {

std::wstring Utf8ToWide(const std::string& utf8) {
  if (utf8.empty()) {
    return std::wstring();
  }
  const int len = MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(),
                                      static_cast<int>(utf8.size()), nullptr, 0);
  if (len <= 0) {
    return std::wstring();
  }
  std::wstring wide(static_cast<size_t>(len), L'\0');
  MultiByteToWideChar(CP_UTF8, 0, utf8.c_str(),
                      static_cast<int>(utf8.size()), wide.data(), len);
  return wide;
}

bool WideToUtf8(const wchar_t* wide, std::string* out) {
  const int len = WideCharToMultiByte(CP_UTF8, 0, wide, -1, nullptr, 0, nullptr,
                                      nullptr);
  if (len <= 1) {
    return false;
  }
  std::string utf8(static_cast<size_t>(len - 1), '\0');
  WideCharToMultiByte(CP_UTF8, 0, wide, -1, utf8.data(), len, nullptr, nullptr);
  *out = std::move(utf8);
  return true;
}

bool LookupString(const flutter::EncodableValue* args, const char* key,
                  std::string* out) {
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

class FileDialogBridge {
 public:
  static FileDialogBridge* Instance() {
    static FileDialogBridge instance;
    return &instance;
  }

  void Register(flutter::FlutterEngine* engine) {
    if (registered_ || engine == nullptr) {
      return;
    }
    channel_ = std::make_unique<flutter::MethodChannel<flutter::EncodableValue>>(
        engine->messenger(), "catclaw/file_dialog",
        &flutter::StandardMethodCodec::GetInstance());
    channel_->SetMethodCallHandler(
        [](const flutter::MethodCall<flutter::EncodableValue>& call,
           std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>>
               result) {
          FileDialogBridge::Instance()->HandleCall(call, std::move(result));
        });
    registered_ = true;
  }

 private:
  void HandleCall(
      const flutter::MethodCall<flutter::EncodableValue>& call,
      std::unique_ptr<flutter::MethodResult<flutter::EncodableValue>> result) {
    if (call.method_name() != "pickFile") {
      result->NotImplemented();
      return;
    }
    std::wstring title = L"选择文件";
    std::string requested_title;
    if (LookupString(call.arguments(), "title", &requested_title)) {
      std::wstring converted = Utf8ToWide(requested_title);
      if (!converted.empty()) {
        title = std::move(converted);
      }
    }
    wchar_t path[4096] = {0};
    OPENFILENAMEW ofn = {};
    ofn.lStructSize = sizeof(ofn);
    ofn.hwndOwner = GetActiveWindow();
    ofn.lpstrFilter = L"所有文件\0*.*\0\0";
    ofn.lpstrFile = path;
    ofn.nMaxFile = static_cast<DWORD>(sizeof(path) / sizeof(path[0]));
    ofn.lpstrTitle = title.c_str();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR |
                OFN_EXPLORER;
    if (GetOpenFileNameW(&ofn) == TRUE) {
      std::string utf8;
      if (WideToUtf8(path, &utf8)) {
        result->Success(flutter::EncodableValue(utf8));
        return;
      }
    }
    result->Success();
  }

  bool registered_ = false;
  std::unique_ptr<flutter::MethodChannel<flutter::EncodableValue>> channel_;
};

}  // namespace

void RegisterMzFileDialog(flutter::FlutterEngine* engine) {
  FileDialogBridge::Instance()->Register(engine);
}
