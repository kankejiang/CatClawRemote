import 'dart:ui' as ui;

import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../state/app_state.dart';
import '../theme/mz_theme.dart';

/// T4.3/T4.4：真实 Rust FFI 会话画面组件与键鼠采集转发。
///
/// - 支持适应窗口（保持比例居中留黑边）/ 铺满窗口两种布局；
/// - JPEG 回退帧用 `Image.memory` 显示；H.264 软件解码后的 RGBA 帧优先通过原生平台纹理
///   （`Texture`，由 `mz_ffi_copy_latest_rgba` 直接拉取像素）合成显示，原生桥不可用时回退
///   `ui.decodeImageFromPixels` + `RawImage`；
/// - 鼠标移动/左中右键/滚轮经归一化坐标发送到 Rust FFI；
/// - 键盘事件映射为 X11 keysym 发送到 Rust FFI。
class NativeRemoteView extends StatefulWidget {
  const NativeRemoteView({super.key, required this.state});

  final AppState state;

  @override
  State<NativeRemoteView> createState() => _NativeRemoteViewState();
}

class _NativeRemoteViewState extends State<NativeRemoteView> {
  final FocusNode _focusNode = FocusNode(debugLabel: 'native-remote-view');
  int? _pressedButton;
  ui.Image? _rgbaImage;
  int _rgbaImageSeq = -1;
  int _decodingSeq = -1;
  int _requestedSeq = -1;

  @override
  void dispose() {
    _focusNode.dispose();
    _rgbaImage?.dispose();
    super.dispose();
  }

  void _requestRgbaDecode(int seq, Uint8List bytes, int width, int height) {
    if (seq == _rgbaImageSeq || seq == _decodingSeq || seq == _requestedSeq) {
      return;
    }
    if (width <= 0 || height <= 0 || bytes.length < width * height * 4) {
      return;
    }
    _requestedSeq = seq;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      final state = widget.state;
      if (state.nativeFrameSeq != seq || state.nativeFrameFormat != 'rgba') {
        return;
      }
      final latest = state.nativeFrameBytes;
      if (latest == null || latest.length < width * height * 4) {
        return;
      }
      _decodingSeq = seq;
      ui.decodeImageFromPixels(latest, width, height, ui.PixelFormat.rgba8888, (
        image,
      ) {
        if (!mounted || widget.state.nativeFrameSeq != seq) {
          image.dispose();
          if (_decodingSeq == seq) _decodingSeq = -1;
          return;
        }
        setState(() {
          _rgbaImage?.dispose();
          _rgbaImage = image;
          _rgbaImageSeq = seq;
          _decodingSeq = -1;
        });
      });
    });
  }

  @override
  Widget build(BuildContext context) {
    final state = widget.state;
    final frame = state.nativeFrameBytes;
    final resolutionWidth =
        state.nativeFrameWidth ?? state.selectedMonitor.width;
    final resolutionHeight =
        state.nativeFrameHeight ?? state.selectedMonitor.height;
    final fitLabel = state.fitMode == 'fill' ? '铺满窗口' : '适应窗口';
    final isRgba = state.nativeFrameFormat == 'rgba';
    final textureId = isRgba ? state.nativeTextureId : null;
    final hasTexture = textureId != null;
    final hasFrame =
        hasTexture || frame != null || (isRgba && state.nativeFrameSeq > 0);
    if (hasTexture && _rgbaImage != null) {
      // 切到平台纹理后释放旧的软件解码图像。
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (!mounted || widget.state.nativeTextureId == null) return;
        setState(() {
          _rgbaImage?.dispose();
          _rgbaImage = null;
          _rgbaImageSeq = -1;
        });
      });
    }
    if (isRgba && !hasTexture && frame != null) {
      _requestRgbaDecode(
        state.nativeFrameSeq,
        frame,
        resolutionWidth,
        resolutionHeight,
      );
    }
    return LayoutBuilder(
      builder: (context, constraints) {
        final frameWidth = constraints.maxWidth;
        final frameHeight = constraints.maxHeight;
        final ratio = resolutionHeight > 0
            ? resolutionWidth / resolutionHeight
            : 16 / 9;
        double contentWidth;
        double contentHeight;
        double left = 0;
        double top = 0;
        if (state.fitMode == 'fill' ||
            frameWidth <= 0 ||
            frameHeight <= 0 ||
            frameWidth / frameHeight == ratio) {
          contentWidth = frameWidth;
          contentHeight = frameHeight;
        } else if (frameWidth / frameHeight > ratio) {
          contentHeight = frameHeight;
          contentWidth = contentHeight * ratio;
          left = (frameWidth - contentWidth) / 2;
        } else {
          contentWidth = frameWidth;
          contentHeight = contentWidth / ratio;
          top = (frameHeight - contentHeight) / 2;
        }

        Offset toNormalized(Offset local) {
          if (contentWidth <= 0 || contentHeight <= 0) return Offset.zero;
          return Offset(
            ((local.dx - left) / contentWidth).clamp(0.0, 1.0),
            ((local.dy - top) / contentHeight).clamp(0.0, 1.0),
          );
        }

        void movePointer(PointerEvent event) {
          if (state.relativePointer) {
            if (contentWidth <= 0 || contentHeight <= 0) return;
            state.sendNativePointerMoveRelative(
              event.delta.dx / contentWidth,
              event.delta.dy / contentHeight,
            );
            return;
          }
          final normalized = toNormalized(event.localPosition);
          state.sendNativePointerMove(normalized.dx, normalized.dy);
        }

        int? buttonFor(int buttons) {
          if ((buttons & kPrimaryButton) != 0) return 1;
          if ((buttons & kSecondaryButton) != 0) return 3;
          if ((buttons & kTertiaryButton) != 0) return 2;
          return null;
        }

        return Focus(
          focusNode: _focusNode,
          autofocus: true,
          onKeyEvent: (node, event) {
            if (event is KeyDownEvent || event is KeyUpEvent) {
              final keysym = keysymForKeyboardEvent(event);
              if (keysym != null) {
                state.sendNativeKey(keysym, event is KeyDownEvent);
                return KeyEventResult.handled;
              }
            }
            return KeyEventResult.ignored;
          },
          child: Listener(
            behavior: HitTestBehavior.opaque,
            onPointerHover: movePointer,
            onPointerMove: movePointer,
            onPointerDown: (event) {
              _focusNode.requestFocus();
              if (!state.relativePointer) movePointer(event);
              final button = buttonFor(event.buttons);
              if (button != null) {
                _pressedButton = button;
                state.sendNativeMouseButton(button, true);
              }
            },
            onPointerUp: (event) {
              if (!state.relativePointer) movePointer(event);
              final button = _pressedButton ?? buttonFor(event.buttons);
              _pressedButton = null;
              if (button != null) {
                state.sendNativeMouseButton(button, false);
              }
            },
            onPointerCancel: (event) {
              final button = _pressedButton;
              _pressedButton = null;
              if (button != null) {
                state.sendNativeMouseButton(button, false);
              }
            },
            onPointerSignal: (event) {
              if (event is PointerScrollEvent) {
                state.sendNativeWheel(
                  event.scrollDelta.dx / 60.0,
                  -event.scrollDelta.dy / 60.0,
                );
              }
            },
            child: MouseRegion(
              cursor: state.remoteCursorShape != null
                  ? SystemMouseCursors.none
                  : MouseCursor.defer,
              child: ClipRect(
                child: Stack(
                  fit: StackFit.expand,
                  children: [
                    const ColoredBox(color: Color(0xFF03060B)),
                    if (hasFrame)
                      Positioned(
                        left: left,
                        top: top,
                        width: contentWidth,
                        height: contentHeight,
                        child: hasTexture
                            ? Texture(
                                textureId: textureId,
                                filterQuality: FilterQuality.low,
                              )
                            : isRgba
                            ? (_rgbaImage != null &&
                                      _rgbaImageSeq == state.nativeFrameSeq
                                  ? RawImage(
                                      image: _rgbaImage,
                                      fit: BoxFit.fill,
                                      filterQuality: FilterQuality.low,
                                    )
                                  : const ColoredBox(color: Color(0xFF03060B)))
                            : frame != null
                            ? Image.memory(
                                frame,
                                key: ValueKey(state.nativeFrameSeq),
                                gaplessPlayback: true,
                                fit: BoxFit.fill,
                                filterQuality: FilterQuality.low,
                                errorBuilder: (context, error, stackTrace) =>
                                    const Center(
                                      child: Text(
                                        '画面帧解码失败',
                                        style: TextStyle(
                                          fontSize: 12,
                                          color: MzColors.muted,
                                        ),
                                      ),
                                    ),
                              )
                            : const ColoredBox(color: Color(0xFF03060B)),
                      )
                    else
                      Center(
                        child: Column(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            const SizedBox(
                              width: 28,
                              height: 28,
                              child: CircularProgressIndicator(strokeWidth: 2),
                            ),
                            const SizedBox(height: 14),
                            Text(
                              state.nativeStatusMessage ?? '已连接，等待首帧…',
                              style: const TextStyle(
                                fontSize: 13,
                                color: MzColors.muted,
                              ),
                            ),
                            const SizedBox(height: 6),
                            Text(
                              state.nativeSasCode != null &&
                                      state.nativeSasCode!.isNotEmpty
                                  ? 'Rust FFI · SAS ${state.nativeSasCode}'
                                  : 'Rust FFI · 安全通道已建立',
                              style: mzMono(size: 10.5, color: MzColors.dim),
                            ),
                          ],
                        ),
                      ),
                    Positioned(
                      top: 14,
                      right: 14,
                      child: Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 9,
                          vertical: 5,
                        ),
                        decoration: BoxDecoration(
                          borderRadius: BorderRadius.circular(8),
                          color: const Color(0xFF05090F)
                              .withValues(alpha: 0.62),
                          border: Border.all(
                            color: Colors.white.withValues(alpha: 0.12),
                          ),
                        ),
                        child: Text(
                          hasFrame
                              ? 'Rust FFI · ${hasTexture ? 'RGBA 纹理' : state.nativeFrameFormat.toUpperCase()} #${state.nativeFrameSeq} · $resolutionWidth×$resolutionHeight · $fitLabel'
                              : 'Rust FFI · 等待首帧 · $fitLabel',
                          style: mzMono(
                            size: 10,
                            color: const Color(0xFFD7E2F2),
                          ),
                        ),
                      ),
                    ),
                    if (hasFrame && state.nativeStatusMessage != null)
                      Positioned(
                        left: 14,
                        bottom: 52,
                        child: Container(
                          padding: const EdgeInsets.symmetric(
                            horizontal: 9,
                            vertical: 5,
                          ),
                          decoration: BoxDecoration(
                            borderRadius: BorderRadius.circular(8),
                            color: const Color(0xFF05090F)
                                .withValues(alpha: 0.72),
                            border: Border.all(
                              color: MzColors.amber.withValues(alpha: 0.35),
                            ),
                          ),
                          child: Text(
                            state.nativeStatusMessage!,
                            style: const TextStyle(
                              fontSize: 11,
                              color: Color(0xFFFFD8A8),
                            ),
                          ),
                        ),
                      ),
                    if (hasFrame &&
                        state.remoteCursorShape != null &&
                        state.remoteCursorWidth > 0 &&
                        state.remoteCursorHeight > 0)
                      Positioned(
                        left:
                            left +
                            state.remoteCursorX * contentWidth -
                            state.remoteCursorHotX *
                                (resolutionWidth > 0
                                    ? contentWidth / resolutionWidth
                                    : 1.0),
                        top:
                            top +
                            state.remoteCursorY * contentHeight -
                            state.remoteCursorHotY *
                                (resolutionHeight > 0
                                    ? contentHeight / resolutionHeight
                                    : 1.0),
                        width:
                            state.remoteCursorWidth *
                            (resolutionWidth > 0
                                ? contentWidth / resolutionWidth
                                : 1.0),
                        height:
                            state.remoteCursorHeight *
                            (resolutionHeight > 0
                                ? contentHeight / resolutionHeight
                                : 1.0),
                        child: IgnorePointer(
                          child: Opacity(
                            opacity: state.remoteCursorVisible ? 1.0 : 0.0,
                            child: RawImage(
                              image: state.remoteCursorShape,
                              fit: BoxFit.fill,
                              filterQuality: FilterQuality.none,
                            ),
                          ),
                        ),
                      ),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
  }
}

/// Flutter 键盘事件 → X11 keysym（与 Windows 被控端 `keysym_to_vk` 约定一致）。
final Map<LogicalKeyboardKey, int> _x11SpecialKeys = {
  LogicalKeyboardKey.escape: 0xff1b,
  LogicalKeyboardKey.tab: 0xff09,
  LogicalKeyboardKey.enter: 0xff0d,
  LogicalKeyboardKey.numpadEnter: 0xff8d,
  LogicalKeyboardKey.backspace: 0xff08,
  LogicalKeyboardKey.delete: 0xffff,
  LogicalKeyboardKey.insert: 0xff63,
  LogicalKeyboardKey.home: 0xff50,
  LogicalKeyboardKey.end: 0xff57,
  LogicalKeyboardKey.pageUp: 0xff55,
  LogicalKeyboardKey.pageDown: 0xff56,
  LogicalKeyboardKey.arrowLeft: 0xff51,
  LogicalKeyboardKey.arrowUp: 0xff52,
  LogicalKeyboardKey.arrowRight: 0xff53,
  LogicalKeyboardKey.arrowDown: 0xff54,
  LogicalKeyboardKey.shiftLeft: 0xffe1,
  LogicalKeyboardKey.shiftRight: 0xffe2,
  LogicalKeyboardKey.controlLeft: 0xffe3,
  LogicalKeyboardKey.controlRight: 0xffe4,
  LogicalKeyboardKey.altLeft: 0xffe9,
  LogicalKeyboardKey.altRight: 0xffea,
  LogicalKeyboardKey.metaLeft: 0xffeb,
  LogicalKeyboardKey.metaRight: 0xffec,
  LogicalKeyboardKey.f1: 0xffbe,
  LogicalKeyboardKey.f2: 0xffbf,
  LogicalKeyboardKey.f3: 0xffc0,
  LogicalKeyboardKey.f4: 0xffc1,
  LogicalKeyboardKey.f5: 0xffc2,
  LogicalKeyboardKey.f6: 0xffc3,
  LogicalKeyboardKey.f7: 0xffc4,
  LogicalKeyboardKey.f8: 0xffc5,
  LogicalKeyboardKey.f9: 0xffc6,
  LogicalKeyboardKey.f10: 0xffc7,
  LogicalKeyboardKey.f11: 0xffc8,
  LogicalKeyboardKey.f12: 0xffc9,
  LogicalKeyboardKey.f13: 0xffca,
  LogicalKeyboardKey.f14: 0xffcb,
  LogicalKeyboardKey.f15: 0xffcc,
  LogicalKeyboardKey.f16: 0xffcd,
  LogicalKeyboardKey.f17: 0xffce,
  LogicalKeyboardKey.f18: 0xffcf,
  LogicalKeyboardKey.f19: 0xffd0,
  LogicalKeyboardKey.f20: 0xffd1,
  LogicalKeyboardKey.f21: 0xffd2,
  LogicalKeyboardKey.f22: 0xffd3,
  LogicalKeyboardKey.f23: 0xffd4,
  LogicalKeyboardKey.f24: 0xffd5,
  LogicalKeyboardKey.capsLock: 0xffe5,
  LogicalKeyboardKey.numLock: 0xff7f,
  LogicalKeyboardKey.scrollLock: 0xff14,
  LogicalKeyboardKey.printScreen: 0xff61,
  LogicalKeyboardKey.pause: 0xff13,
  LogicalKeyboardKey.contextMenu: 0xff67,
  LogicalKeyboardKey.numpad0: 0xffb0,
  LogicalKeyboardKey.numpad1: 0xffb1,
  LogicalKeyboardKey.numpad2: 0xffb2,
  LogicalKeyboardKey.numpad3: 0xffb3,
  LogicalKeyboardKey.numpad4: 0xffb4,
  LogicalKeyboardKey.numpad5: 0xffb5,
  LogicalKeyboardKey.numpad6: 0xffb6,
  LogicalKeyboardKey.numpad7: 0xffb7,
  LogicalKeyboardKey.numpad8: 0xffb8,
  LogicalKeyboardKey.numpad9: 0xffb9,
  LogicalKeyboardKey.numpadDecimal: 0xffae,
  LogicalKeyboardKey.numpadDivide: 0xffaf,
  LogicalKeyboardKey.numpadMultiply: 0xffaa,
  LogicalKeyboardKey.numpadSubtract: 0xffad,
  LogicalKeyboardKey.numpadAdd: 0xffab,
};

int? _keysymForCharacter(String character) {
  final runes = character.runes.toList();
  if (runes.length != 1) return null;
  final code = runes.first;
  if (code >= 0x20 && code <= 0x7e) {
    // ASCII 大写字母归一为小写 keysym，由显式 Shift 事件控制大小写。
    return code >= 0x41 && code <= 0x5a ? code + 0x20 : code;
  }
  if (code > 0x7e && code <= 0x10ffff) {
    // X11 Unicode keysym 约定：0x01000000 + Unicode 码点（Windows SendInput 与 Linux XTEST 临时映射支持）。
    return 0x01000000 + code;
  }
  return null;
}

int? keysymForKeyboardEvent(KeyEvent event) {
  final special = _x11SpecialKeys[event.logicalKey];
  if (special != null) return special;
  final character = event.character;
  if (character != null && character.isNotEmpty) {
    final keysym = _keysymForCharacter(character);
    if (keysym != null) return keysym;
  }
  final label = event.logicalKey.keyLabel;
  if (label.isNotEmpty) {
    return _keysymForCharacter(label);
  }
  return null;
}
