import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:mz_desktop/state/app_state.dart';
import 'package:mz_desktop/state/settings_store.dart';

void main() {
  test('本机设置文件持久化并保留音频选项', () async {
    final dir = await Directory.systemTemp.createTemp('mz-settings-');
    addTearDown(() => dir.delete(recursive: true));
    final store = FileSettingsStore(File('${dir.path}/settings.json'));
    await store.save(
      const DesktopSettings(
        remember: false,
        autoReconnect: false,
        clipboard: false,
        audio: true,
        audioMuted: true,
        audioVolume: 35,
        quality: 'smooth',
        fps: '30',
        decode: 'software',
        hardware: false,
      ),
    );
    final loaded = await store.load();
    expect(loaded, isNotNull);
    expect(loaded!.remember, isFalse);
    expect(loaded.audio, isTrue);
    expect(loaded.audioMuted, isTrue);
    expect(loaded.audioVolume, 35);
    expect(loaded.quality, 'smooth');
    expect(loaded.decode, 'software');
  });

  test('损坏的设置文件安全回退默认值', () async {
    final dir = await Directory.systemTemp.createTemp('mz-settings-bad-');
    addTearDown(() => dir.delete(recursive: true));
    final file = File('${dir.path}/settings.json');
    await file.writeAsString('{bad');
    final store = FileSettingsStore(file);
    expect(await store.load(), isNull);
  });

  test('AppState 恢复设置并在修改时写回', () async {
    final memory = MemorySettingsStore();
    await memory.save(
      const DesktopSettings(
        remember: false,
        autoReconnect: false,
        audioVolume: 20,
        quality: 'smooth',
      ),
    );
    final state = AppState(settingsStore: memory);
    addTearDown(state.dispose);
    await Future<void>.delayed(Duration.zero);
    expect(state.remember, isFalse);
    expect(state.audioVolume, 20);
    state.setField(() => state.quality = 'high');
    await Future<void>.delayed(Duration.zero);
    expect((await memory.load())!.quality, 'high');
    state.resetSettings();
    await Future<void>.delayed(Duration.zero);
    expect(state.quality, 'balanced');
    expect(state.audioVolume, 100);
    expect((await memory.load())!.quality, 'balanced');
  });
}
