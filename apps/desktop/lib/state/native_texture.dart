import 'dart:async';

import 'package:flutter/services.dart';

/// T4.3：Flutter 平台纹理桥（与原生 runner 的 `catclaw/texture` 方法通道对接）。
///
/// 原生侧注册像素缓冲/共享纹理后，纹理回调直接通过 C ABI `mz_ffi_copy_latest_rgba`
/// 从 Rust 最新帧缓冲区拉取 RGBA 像素；Flutter 以 `Texture(textureId)` 合成显示，
/// 无需经 Dart 堆拷贝与 `ui.decodeImageFromPixels`。
abstract class NativeTextureBridge {
  /// 为会话注册平台纹理；原生侧不可用或注册失败时返回 `null`（回退软件显示）。
  Future<int?> register(String sessionId);

  /// 通知原生侧纹理有新帧（触发合成器重新拉取像素）。
  Future<void> markFrame(int textureId);

  /// 注销平台纹理并释放原生资源。
  Future<void> unregister(int textureId);
}

/// 基于 `MethodChannel('catclaw/texture')` 的实现；通道缺失/异常时安全回退。
class MethodChannelNativeTextureBridge implements NativeTextureBridge {
  const MethodChannelNativeTextureBridge({MethodChannel? channel})
    : _channel = channel ?? const MethodChannel('catclaw/texture');

  final MethodChannel _channel;

  @override
  Future<int?> register(String sessionId) async {
    try {
      return await _channel.invokeMethod<int>('registerTexture', {
        'sessionId': sessionId,
      });
    } on MissingPluginException {
      return null;
    } on PlatformException {
      return null;
    }
  }

  @override
  Future<void> markFrame(int textureId) async {
    try {
      await _channel.invokeMethod<void>('markFrame', {'textureId': textureId});
    } on MissingPluginException {
      // 原生纹理桥未注册（如纯 Dart 测试环境）：忽略。
    } on PlatformException {
      // 单帧通知失败不影响后续帧。
    }
  }

  @override
  Future<void> unregister(int textureId) async {
    try {
      await _channel.invokeMethod<void>('unregisterTexture', {
        'textureId': textureId,
      });
    } on MissingPluginException {
      // 原生纹理桥未注册：忽略。
    } on PlatformException {
      // 忽略注销失败；会话结束/进程退出时由原生侧回收。
    }
  }
}
