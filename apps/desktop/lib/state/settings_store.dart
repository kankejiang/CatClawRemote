import 'dart:convert';
import 'dart:io';

/// 本机偏好设置（不含连接码/密码）。
class DesktopSettings {
  const DesktopSettings({
    this.remember = true,
    this.autoReconnect = true,
    this.clipboard = true,
    this.audio = false,
    this.audioMuted = false,
    this.audioVolume = 100,
    this.quality = 'balanced',
    this.fps = '60',
    this.decode = 'auto',
    this.hardware = true,
  });

  final bool remember;
  final bool autoReconnect;
  final bool clipboard;
  final bool audio;
  final bool audioMuted;
  final int audioVolume;
  final String quality;
  final String fps;
  final String decode;
  final bool hardware;
}

abstract class SettingsStore {
  Future<DesktopSettings?> load();

  Future<void> save(DesktopSettings settings);
}

class MemorySettingsStore implements SettingsStore {
  DesktopSettings? _settings;

  @override
  Future<DesktopSettings?> load() async => _settings;

  @override
  Future<void> save(DesktopSettings settings) async {
    _settings = settings;
  }
}

class FileSettingsStore implements SettingsStore {
  FileSettingsStore(this.file);

  factory FileSettingsStore.defaultStore() {
    final env = Platform.environment;
    final Directory dir;
    if (Platform.isWindows) {
      final base = env['APPDATA'];
      dir = Directory(
        base == null || base.isEmpty
            ? '${Directory.current.path}\\CatClawRemote'
            : '$base\\CatClawRemote',
      );
    } else {
      final base = env['XDG_CONFIG_HOME'];
      final home = env['HOME'];
      dir = Directory(
        base != null && base.isNotEmpty
            ? '$base/catclaw-remote'
            : '${home ?? Directory.current.path}/.config/catclaw-remote',
      );
    }
    return FileSettingsStore(File('${dir.path}/settings.json'));
  }

  final File file;

  @override
  Future<DesktopSettings?> load() async {
    try {
      if (!await file.exists()) return null;
      final decoded = jsonDecode(await file.readAsString());
      if (decoded is! Map) return null;
      return DesktopSettings(
        remember: decoded['remember'] is bool ? decoded['remember'] as bool : true,
        autoReconnect: decoded['autoReconnect'] is bool
            ? decoded['autoReconnect'] as bool
            : true,
        clipboard: decoded['clipboard'] is bool
            ? decoded['clipboard'] as bool
            : true,
        audio: decoded['audio'] is bool ? decoded['audio'] as bool : false,
        audioMuted: decoded['audioMuted'] is bool
            ? decoded['audioMuted'] as bool
            : false,
        audioVolume: decoded['audioVolume'] is num
            ? (decoded['audioVolume'] as num).toInt().clamp(0, 100)
            : 100,
        quality: decoded['quality']?.toString() ?? 'balanced',
        fps: decoded['fps']?.toString() ?? '60',
        decode: decoded['decode']?.toString() ?? 'auto',
        hardware: decoded['hardware'] is bool
            ? decoded['hardware'] as bool
            : true,
      );
    } catch (_) {
      return null;
    }
  }

  @override
  Future<void> save(DesktopSettings settings) async {
    try {
      await file.parent.create(recursive: true);
      await file.writeAsString(
        jsonEncode(<String, Object>{
          'remember': settings.remember,
          'autoReconnect': settings.autoReconnect,
          'clipboard': settings.clipboard,
          'audio': settings.audio,
          'audioMuted': settings.audioMuted,
          'audioVolume': settings.audioVolume,
          'quality': settings.quality,
          'fps': settings.fps,
          'decode': settings.decode,
          'hardware': settings.hardware,
        }),
        flush: true,
      );
    } catch (_) {
      // 设置持久化失败不影响使用。
    }
  }
}
