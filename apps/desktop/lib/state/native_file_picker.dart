import 'package:flutter/services.dart';

/// T4.8/L11：图形文件选择器桥（Linux GTK `GtkFileChooserDialog` / Windows `GetOpenFileNameW`）。
abstract class NativeFilePicker {
  Future<String?> pickFile({String title});
}

class MethodChannelNativeFilePicker implements NativeFilePicker {
  const MethodChannelNativeFilePicker({
    this.channel = const MethodChannel('catclaw/file_dialog'),
  });

  final MethodChannel channel;

  @override
  Future<String?> pickFile({String title = '选择文件'}) async {
    final path = await channel.invokeMethod<String>('pickFile', {
      'title': title,
    });
    if (path == null || path.trim().isEmpty) return null;
    return path;
  }
}
