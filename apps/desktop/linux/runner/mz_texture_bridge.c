#include "mz_texture_bridge.h"

#include <dlfcn.h>
#include <string.h>

// 与 crates/mz-ffi/src/c_api.rs 中 `MzFfiFrameInfo` 布局保持一致。
typedef struct {
  uint32_t width;
  uint32_t height;
  uint32_t seq;
  size_t bytes;
} MzFfiFrameInfo;

typedef int32_t (*MzCopyLatestRgbaFn)(const uint8_t* session_id_ptr,
                                      size_t session_id_len,
                                      uint8_t* dst_ptr,
                                      size_t dst_len,
                                      MzFfiFrameInfo* info);

// 解析 Rust FFI C ABI 符号：优先 MZ_FFI_LIB_PATH，其次可执行文件同目录 lib/ 与
// 可执行文件同目录，最后交给动态链接器搜索（rpath $ORIGIN/lib）。
static MzCopyLatestRgbaFn resolve_copy_fn(void) {
  static MzCopyLatestRgbaFn fn = NULL;
  static gboolean warned = FALSE;
  if (fn != NULL) {
    return fn;
  }
  const char* env = g_getenv("MZ_FFI_LIB_PATH");
  if (env != NULL && env[0] != '\0') {
    void* handle = dlopen(env, RTLD_NOW | RTLD_LOCAL);
    if (handle != NULL) {
      fn = (MzCopyLatestRgbaFn)dlsym(handle, "mz_ffi_copy_latest_rgba");
      if (fn == NULL) {
        dlclose(handle);
      }
    }
  }
  if (fn == NULL) {
    g_autofree gchar* exe = g_file_read_link("/proc/self/exe", NULL);
    if (exe != NULL) {
      g_autofree gchar* dir = g_path_get_dirname(exe);
      const gchar* suffixes[] = {"/lib/libmz_ffi.so", "/libmz_ffi.so"};
      for (size_t i = 0; i < G_N_ELEMENTS(suffixes) && fn == NULL; i++) {
        g_autofree gchar* path = g_strconcat(dir, suffixes[i], NULL);
        void* handle = dlopen(path, RTLD_NOW | RTLD_LOCAL);
        if (handle != NULL) {
          fn = (MzCopyLatestRgbaFn)dlsym(handle, "mz_ffi_copy_latest_rgba");
          if (fn == NULL) {
            dlclose(handle);
          }
        }
      }
    }
  }
  if (fn == NULL) {
    void* handle = dlopen("libmz_ffi.so", RTLD_NOW | RTLD_LOCAL);
    if (handle != NULL) {
      fn = (MzCopyLatestRgbaFn)dlsym(handle, "mz_ffi_copy_latest_rgba");
      if (fn == NULL) {
        dlclose(handle);
      }
    }
  }
  if (fn == NULL && !warned) {
    warned = TRUE;
    g_warning(
        "mz_texture_bridge: 无法加载 mz_ffi_copy_latest_rgba（平台纹理回退为软件显示）");
  }
  return fn;
}

// ---- 像素缓冲平台纹理（FlPixelBufferTexture） ----

typedef struct _MzFrameTexture MzFrameTexture;
typedef struct _MzFrameTextureClass MzFrameTextureClass;

struct _MzFrameTexture {
  FlPixelBufferTexture parent_instance;
  gchar* session_id;
  uint8_t* buffer;
  size_t buffer_capacity;
  uint32_t width;
  uint32_t height;
  uint32_t seq;
  gboolean has_frame;
  GMutex mutex;
};

struct _MzFrameTextureClass {
  FlPixelBufferTextureClass parent_class;
};

G_DEFINE_TYPE(MzFrameTexture, mz_frame_texture, fl_pixel_buffer_texture_get_type())

#define MZ_FRAME_TEXTURE(obj) ((MzFrameTexture*)(obj))

static gboolean mz_frame_texture_copy_pixels(FlPixelBufferTexture* texture,
                                             const uint8_t** out_buffer,
                                             uint32_t* width,
                                             uint32_t* height,
                                             GError** error) {
  MzFrameTexture* self = MZ_FRAME_TEXTURE(texture);
  (void)error;
  MzCopyLatestRgbaFn copy_fn = resolve_copy_fn();
  g_mutex_lock(&self->mutex);
  gboolean ok = FALSE;
  if (copy_fn != NULL) {
    for (int attempt = 0; attempt < 2; attempt++) {
      MzFfiFrameInfo info;
      memset(&info, 0, sizeof(info));
      int32_t rc = copy_fn((const uint8_t*)self->session_id,
                           strlen(self->session_id), self->buffer,
                           self->buffer_capacity, &info);
      if (rc == 0) {
        self->width = info.width;
        self->height = info.height;
        self->seq = info.seq;
        self->has_frame = TRUE;
        ok = TRUE;
        break;
      }
      if (rc == -2 && info.bytes > self->buffer_capacity) {
        uint8_t* grown = (uint8_t*)g_realloc(self->buffer, info.bytes);
        if (grown == NULL) {
          break;
        }
        self->buffer = grown;
        self->buffer_capacity = info.bytes;
        continue;
      }
      break;
    }
  }
  if (ok && self->buffer != NULL && self->width > 0 && self->height > 0) {
    *out_buffer = self->buffer;
    *width = self->width;
    *height = self->height;
    g_mutex_unlock(&self->mutex);
    return TRUE;
  }
  if (self->has_frame && self->buffer != NULL) {
    // 拉取失败时复用上一帧，避免画面闪烁。
    *out_buffer = self->buffer;
    *width = self->width;
    *height = self->height;
    g_mutex_unlock(&self->mutex);
    return TRUE;
  }
  g_mutex_unlock(&self->mutex);
  // 尚无 RGBA 帧：返回 1×1 透明像素占位，等待首个帧后的 markFrame 触发重绘。
  static const uint8_t kTransparentPixel[4] = {0, 0, 0, 0};
  *out_buffer = kTransparentPixel;
  *width = 1;
  *height = 1;
  return TRUE;
}

static void mz_frame_texture_finalize(GObject* object) {
  MzFrameTexture* self = MZ_FRAME_TEXTURE(object);
  g_clear_pointer(&self->session_id, g_free);
  g_clear_pointer(&self->buffer, g_free);
  g_mutex_clear(&self->mutex);
  G_OBJECT_CLASS(mz_frame_texture_parent_class)->finalize(object);
}

static void mz_frame_texture_class_init(MzFrameTextureClass* klass) {
  G_OBJECT_CLASS(klass)->finalize = mz_frame_texture_finalize;
  FL_PIXEL_BUFFER_TEXTURE_CLASS(klass)->copy_pixels =
      mz_frame_texture_copy_pixels;
}

static void mz_frame_texture_init(MzFrameTexture* self) {
  self->session_id = NULL;
  self->buffer = NULL;
  self->buffer_capacity = 0;
  self->width = 0;
  self->height = 0;
  self->seq = 0;
  self->has_frame = FALSE;
  g_mutex_init(&self->mutex);
}

// ---- `catclaw/texture` 方法通道 ----

typedef struct {
  FlMethodChannel* channel;
  FlTextureRegistrar* registrar;
  GHashTable* textures;  // gint64 texture_id -> MzFrameTexture*
} MzTextureBridge;

static gboolean texture_id_from_args(FlValue* args, gint64* out_id) {
  if (args == NULL || fl_value_get_type(args) != FL_VALUE_TYPE_MAP) {
    return FALSE;
  }
  FlValue* value = fl_value_lookup_string(args, "textureId");
  if (value == NULL || fl_value_get_type(value) != FL_VALUE_TYPE_INT) {
    return FALSE;
  }
  *out_id = fl_value_get_int(value);
  return TRUE;
}

static void method_call_cb(FlMethodChannel* channel,
                           FlMethodCall* method_call,
                           gpointer user_data) {
  (void)channel;
  MzTextureBridge* bridge = (MzTextureBridge*)user_data;
  const gchar* method = fl_method_call_get_name(method_call);
  FlValue* args = fl_method_call_get_args(method_call);
  g_autoptr(FlMethodResponse) response = NULL;

  if (strcmp(method, "registerTexture") == 0) {
    const gchar* session_id = NULL;
    if (args != NULL && fl_value_get_type(args) == FL_VALUE_TYPE_MAP) {
      FlValue* value = fl_value_lookup_string(args, "sessionId");
      if (value != NULL && fl_value_get_type(value) == FL_VALUE_TYPE_STRING) {
        session_id = fl_value_get_string(value);
      }
    }
    if (session_id == NULL || session_id[0] == '\0') {
      response = FL_METHOD_RESPONSE(
          fl_method_error_response_new("bad-args", "sessionId 不能为空", NULL));
    } else {
      MzFrameTexture* texture =
          MZ_FRAME_TEXTURE(g_object_new(mz_frame_texture_get_type(), NULL));
      texture->session_id = g_strdup(session_id);
      if (!fl_texture_registrar_register_texture(bridge->registrar,
                                                 FL_TEXTURE(texture))) {
        g_object_unref(texture);
        response = FL_METHOD_RESPONSE(fl_method_error_response_new(
            "register-failed", "注册平台纹理失败", NULL));
      } else {
        gint64 texture_id = fl_texture_get_id(FL_TEXTURE(texture));
        gint64* key = g_new(gint64, 1);
        *key = texture_id;
        g_hash_table_insert(bridge->textures, key, texture);
        g_autoptr(FlValue) result = fl_value_new_int(texture_id);
        response =
            FL_METHOD_RESPONSE(fl_method_success_response_new(result));
      }
    }
  } else if (strcmp(method, "markFrame") == 0) {
    gint64 texture_id = 0;
    if (!texture_id_from_args(args, &texture_id)) {
      response = FL_METHOD_RESPONSE(
          fl_method_error_response_new("bad-args", "textureId 无效", NULL));
    } else {
      MzFrameTexture* texture =
          g_hash_table_lookup(bridge->textures, &texture_id);
      if (texture != NULL) {
        fl_texture_registrar_mark_texture_frame_available(
            bridge->registrar, FL_TEXTURE(texture));
      }
      response =
          FL_METHOD_RESPONSE(fl_method_success_response_new(NULL));
    }
  } else if (strcmp(method, "unregisterTexture") == 0) {
    gint64 texture_id = 0;
    if (!texture_id_from_args(args, &texture_id)) {
      response = FL_METHOD_RESPONSE(
          fl_method_error_response_new("bad-args", "textureId 无效", NULL));
    } else {
      MzFrameTexture* texture =
          g_hash_table_lookup(bridge->textures, &texture_id);
      if (texture != NULL) {
        fl_texture_registrar_unregister_texture(bridge->registrar,
                                                FL_TEXTURE(texture));
        g_hash_table_remove(bridge->textures, &texture_id);
      }
      response =
          FL_METHOD_RESPONSE(fl_method_success_response_new(NULL));
    }
  } else {
    response = FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }

  if (response != NULL) {
    g_autoptr(GError) error = NULL;
    if (!fl_method_call_respond(method_call, response, &error)) {
      g_warning("mz_texture_bridge: 响应方法调用失败: %s",
                error != NULL ? error->message : "未知错误");
    }
  }
}

void mz_texture_bridge_register(FlPluginRegistry* registry) {
  FlPluginRegistrar* registrar = fl_plugin_registry_get_registrar_for_plugin(
      registry, "MzTextureBridge");
  FlBinaryMessenger* messenger = fl_plugin_registrar_get_messenger(registrar);
  FlTextureRegistrar* texture_registrar =
      fl_plugin_registrar_get_texture_registrar(registrar);
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();

  MzTextureBridge* bridge = g_new0(MzTextureBridge, 1);
  bridge->registrar = texture_registrar;
  bridge->textures =
      g_hash_table_new_full(g_int64_hash, g_int64_equal, g_free, g_object_unref);
  bridge->channel = fl_method_channel_new(messenger, "catclaw/texture",
                                          FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(bridge->channel, method_call_cb,
                                            bridge, NULL);
  g_debug("mz_texture_bridge: 已注册 catclaw/texture 平台纹理通道");
}
