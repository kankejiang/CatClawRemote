import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:mz_desktop/state/app_state.dart';
import 'package:mz_desktop/state/recent_connection_store.dart';

void main() {
  test('最近连接文件持久化仅保存地址、名称与时间', () async {
    final dir = await Directory.systemTemp.createTemp('mz-recent-');
    addTearDown(() => dir.delete(recursive: true));
    final store = FileRecentConnectionStore(File('${dir.path}/recent.json'));
    final now = DateTime.utc(2026, 12, 27, 1, 2, 3);
    await store.save([
      RecentConnection(name: '书房', address: '10.0.0.8:8080', lastConnectedAt: now),
    ]);
    final loaded = await store.load();
    expect(loaded, hasLength(1));
    expect(loaded.single.name, '书房');
    expect(loaded.single.address, '10.0.0.8:8080');
    expect(loaded.single.lastConnectedAt, now);
  });

  test('损坏的最近连接文件不会阻塞应用启动', () async {
    final dir = await Directory.systemTemp.createTemp('mz-recent-bad-');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}/recent.json');
    await file.writeAsString('{not-json');
    final store = FileRecentConnectionStore(file);
    expect(await store.load(), isEmpty);
  });

  test('AppState 可从注入的最近连接存储恢复列表', () async {
    final memory = MemoryRecentConnectionStore();
    await memory.save([
      RecentConnection(
        name: '办公室',
        address: '192.168.1.10:8080',
        lastConnectedAt: DateTime.utc(2026, 12, 27),
      ),
    ]);
    final state = AppState(recentStore: memory);
    addTearDown(state.dispose);
    await Future<void>.delayed(Duration.zero);
    expect(state.recentConnections.single.address, '192.168.1.10:8080');
    state.removeRecentConnection(state.recentConnections.single);
    expect(state.recentConnections, isEmpty);
    state.clearRecentConnections();
    expect(state.recentConnections, isEmpty);
  });
}
