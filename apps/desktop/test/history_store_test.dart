import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:mz_desktop/state/app_state.dart';
import 'package:mz_desktop/state/history_store.dart';

void main() {
  test('会话历史文件持久化并生成相对时间', () async {
    final dir = await Directory.systemTemp.createTemp('mz-history-');
    addTearDown(() => dir.delete(recursive: true));
    final store = FileHistoryStore(File('${dir.path}/history.json'));
    final recordedAt = DateTime.now().subtract(const Duration(days: 3));
    await store.save([
      HistoryEntry(
        name: '书房电脑',
        id: '10.0.0.8:8080',
        os: 'win',
        date: '刚刚',
        duration: '12 分 03 秒',
        latency: '18 ms',
        status: '已结束',
        recordedAt: recordedAt,
      ),
    ]);
    final loaded = await store.load();
    expect(loaded, hasLength(1));
    expect(loaded.single.name, '书房电脑');
    expect(loaded.single.id, '10.0.0.8:8080');
    expect(loaded.single.date, '3 天前');
  });

  test('损坏的会话历史文件不会阻塞应用启动', () async {
    final dir = await Directory.systemTemp.createTemp('mz-history-bad-');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}/history.json');
    await file.writeAsString('not-json');
    final store = FileHistoryStore(file);
    expect(await store.load(), isEmpty);
  });

  test('AppState 可从注入的会话历史存储恢复列表', () async {
    final memory = MemoryHistoryStore();
    await memory.save([
      HistoryEntry(
        name: '办公室',
        id: '192.168.1.10:8080',
        os: 'linux',
        date: '刚刚',
        duration: '1 分钟',
        latency: '5 ms',
        status: '已结束',
        recordedAt: DateTime.now(),
      ),
    ]);
    final state = AppState(historyStore: memory);
    addTearDown(state.dispose);
    await Future<void>.delayed(Duration.zero);
    expect(state.history.single.name, '办公室');
    state.historyQuery = '办公';
    expect(state.filteredHistory, hasLength(1));
    state.historyQuery = '不存在';
    expect(state.filteredHistory, isEmpty);
    state.historyQuery = '';
    state.removeHistoryEntry(state.history.single);
    expect(state.history, isEmpty);
    state.clearHistory();
    expect(state.history, isEmpty);
  });
}
