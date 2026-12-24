#ifndef MZ_TEXTURE_BRIDGE_H_
#define MZ_TEXTURE_BRIDGE_H_

#include <flutter_linux/flutter_linux.h>

#ifdef __cplusplus
extern "C" {
#endif

// 注册 `catclaw/texture` 方法通道与像素缓冲平台纹理（T4.3）。
//
// Dart 侧通过该通道注册当前会话纹理（registerTexture）、在收到 RGBA 帧时通知
// 合成器拉取像素（markFrame）以及会话结束时注销（unregisterTexture）；原生纹理
// 回调通过 `mz_ffi_copy_latest_rgba` 直接从 Rust 最新帧缓冲区拷贝 RGBA 像素。
void mz_texture_bridge_register(FlPluginRegistry* registry);

#ifdef __cplusplus
}
#endif

#endif  // MZ_TEXTURE_BRIDGE_H_
