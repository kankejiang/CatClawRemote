import 'dart:convert';
import 'dart:io';

class RecentConnection {
  const RecentConnection({
    required this.name,
    required this.address,
    required this.lastConnectedAt,
  });

  final String name;
  final String address;
  final DateTime lastConnectedAt;
}

/// 最近连接持久化（仅地址/名称/时间，不保存连接码）。
abstract class RecentConnectionStore {
  Future<List<RecentConnection>> load();

  Future<void> save(List<RecentConnection> connections);
}

class MemoryRecentConnectionStore implements RecentConnectionStore {
  List<RecentConnection> _items = <RecentConnection>[];

  @override
  Future<List<RecentConnection>> load() async => List.of(_items);

  @override
  Future<void> save(List<RecentConnection> connections) async {
    _items = List.of(connections);
  }
}

class FileRecentConnectionStore implements RecentConnectionStore {
  FileRecentConnectionStore(this.file);

  factory FileRecentConnectionStore.defaultStore() {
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
    return FileRecentConnectionStore(File('${dir.path}/recent_connections.json'));
  }

  final File file;

  @override
  Future<List<RecentConnection>> load() async {
    try {
      if (!await file.exists()) return <RecentConnection>[];
      final decoded = jsonDecode(await file.readAsString());
      if (decoded is! List) return <RecentConnection>[];
      return decoded
          .whereType<Map>()
          .map((item) {
            final name = item['name']?.toString() ?? '';
            final address = item['address']?.toString() ?? '';
            final time = DateTime.tryParse(item['lastConnectedAt']?.toString() ?? '');
            if (name.isEmpty || address.isEmpty || time == null) return null;
            return RecentConnection(
              name: name,
              address: address,
              lastConnectedAt: time,
            );
          })
          .whereType<RecentConnection>()
          .take(8)
          .toList();
    } catch (_) {
      return <RecentConnection>[];
    }
  }

  @override
  Future<void> save(List<RecentConnection> connections) async {
    try {
      await file.parent.create(recursive: true);
      final payload = connections
          .take(8)
          .map(
            (item) => <String, String>{
              'name': item.name,
              'address': item.address,
              'lastConnectedAt': item.lastConnectedAt.toIso8601String(),
            },
          )
          .toList();
      await file.writeAsString(jsonEncode(payload), flush: true);
    } catch (_) {
      // 持久化失败不阻塞连接；内存列表仍然可用。
    }
  }
}
