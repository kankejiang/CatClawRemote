import 'dart:convert';
import 'dart:io';

class HistoryEntry {
  const HistoryEntry({
    required this.name,
    required this.id,
    required this.os,
    required this.date,
    required this.duration,
    required this.latency,
    required this.status,
    this.recordedAt,
  });

  final String name;
  final String id;
  final String os;
  final String date;
  final String duration;
  final String latency;
  final String status;
  final DateTime? recordedAt;
}

abstract class HistoryStore {
  Future<List<HistoryEntry>> load();

  Future<void> save(List<HistoryEntry> entries);
}

class MemoryHistoryStore implements HistoryStore {
  List<HistoryEntry> _items = <HistoryEntry>[];

  @override
  Future<List<HistoryEntry>> load() async => List.of(_items);

  @override
  Future<void> save(List<HistoryEntry> entries) async {
    _items = List.of(entries);
  }
}

class FileHistoryStore implements HistoryStore {
  FileHistoryStore(this.file);

  factory FileHistoryStore.defaultStore() {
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
    return FileHistoryStore(File('${dir.path}/session_history.json'));
  }

  final File file;

  @override
  Future<List<HistoryEntry>> load() async {
    try {
      if (!await file.exists()) return <HistoryEntry>[];
      final decoded = jsonDecode(await file.readAsString());
      if (decoded is! List) return <HistoryEntry>[];
      return decoded
          .whereType<Map>()
          .map((item) {
            final name = item['name']?.toString() ?? '';
            final id = item['id']?.toString() ?? '';
            final recordedAt = DateTime.tryParse(
              item['recordedAt']?.toString() ?? '',
            );
            if (name.isEmpty || id.isEmpty || recordedAt == null) return null;
            return HistoryEntry(
              name: name,
              id: id,
              os: item['os']?.toString() ?? 'win',
              date: _relativeDate(recordedAt),
              duration: item['duration']?.toString() ?? '',
              latency: item['latency']?.toString() ?? '',
              status: item['status']?.toString() ?? '已结束',
              recordedAt: recordedAt,
            );
          })
          .whereType<HistoryEntry>()
          .take(20)
          .toList();
    } catch (_) {
      return <HistoryEntry>[];
    }
  }

  @override
  Future<void> save(List<HistoryEntry> entries) async {
    try {
      await file.parent.create(recursive: true);
      final payload = entries
          .take(20)
          .map(
            (item) => <String, String>{
              'name': item.name,
              'id': item.id,
              'os': item.os,
              'duration': item.duration,
              'latency': item.latency,
              'status': item.status,
              'recordedAt':
                  (item.recordedAt ?? DateTime.now()).toIso8601String(),
            },
          )
          .toList();
      await file.writeAsString(jsonEncode(payload), flush: true);
    } catch (_) {
      // 历史记录持久化失败不影响会话。
    }
  }
}

String _relativeDate(DateTime time) {
  final diff = DateTime.now().difference(time);
  if (diff.inMinutes < 1) return '刚刚';
  if (diff.inHours < 1) return '${diff.inMinutes} 分钟前';
  if (diff.inDays < 1) return '${diff.inHours} 小时前';
  return '${diff.inDays} 天前';
}
