import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:mz_desktop/state/direct_endpoint.dart';

void main() {
  group('DirectEndpoint', () {
    test('parses host, port, path and defaults', () {
      final bare = DirectEndpoint.parse('desktop.example.test');
      expect(bare.host, 'desktop.example.test');
      expect(bare.scheme, 'ws');
      expect(bare.port, 8080);
      expect(bare.path, '/ws');
      expect(bare.url, 'ws://desktop.example.test:8080/ws');
      expect(bare.hostKey, 'desktop.example.test:8080');
      expect(bare.displayAddress, 'desktop.example.test');
      expect(bare.isIpLiteral, isFalse);
      expect(bare.isSecure, isFalse);

      final secure = DirectEndpoint.parse('desktop.example.test:8443');
      expect(secure.url, 'ws://desktop.example.test:8443/ws');

      final full = DirectEndpoint.parse('wss://desktop.example.test:9443/custom');
      expect(full.scheme, 'wss');
      expect(full.isSecure, isTrue);
      expect(full.port, 9443);
      expect(full.path, '/custom');
      expect(full.displayAddress, 'desktop.example.test:9443');
      expect(DirectEndpoint.parse('wss://desktop.example.test').port, 8443);

      final ipv4 = DirectEndpoint.parse('10.0.0.108');
      expect(ipv4.host, '10.0.0.108');
      expect(ipv4.isIpLiteral, isTrue);
      expect(ipv4.url, 'ws://10.0.0.108:8080/ws');

      final ipv6 = DirectEndpoint.parse('[2001:db8::10]:8443');
      expect(ipv6.host, '2001:db8::10');
      expect(ipv6.isIpLiteral, isTrue);
      expect(ipv6.url, 'ws://[2001:db8::10]:8443/ws');
      expect(ipv6.hostKey, '[2001:db8::10]:8443');
      expect(ipv6.displayAddress, '[2001:db8::10]:8443');

      final bareIpv6 = DirectEndpoint.parse('2001:db8::10');
      expect(bareIpv6.url, 'ws://[2001:db8::10]:8080/ws');
      expect(bareIpv6.isIpLiteral, isTrue);

      final secureIpv6 = DirectEndpoint.parse('wss://[2001:db8::10]:8443/ws');
      expect(secureIpv6.url, 'wss://[2001:db8::10]:8443/ws');
      expect(secureIpv6.isSecure, isTrue);
    });

    test('rejects invalid direct addresses with Chinese messages', () {
      expect(
        () => DirectEndpoint.parse(''),
        throwsA(isA<FormatException>().having((e) => e.message, 'message', contains('请输入被控电脑的 IP 或域名'))),
      );
      expect(
        () => DirectEndpoint.parse('http://desktop.example.test'),
        throwsA(isA<FormatException>()),
      );
      expect(
        () => DirectEndpoint.parse('wss://user:pass@desktop.example.test'),
        throwsA(isA<FormatException>().having((e) => e.message, 'message', contains('用户名'))),
      );
      expect(
        () => DirectEndpoint.parse('wss://desktop.example.test:8443/ws?token=1'),
        throwsA(isA<FormatException>().having((e) => e.message, 'message', contains('查询参数'))),
      );
      expect(
        () => DirectEndpoint.parse('bad code!'),
        throwsA(isA<FormatException>()),
      );
      expect(
        () => DirectEndpoint.parse('wss://desktop.example.test:99999'),
        throwsA(isA<FormatException>()),
      );
    });
  });

  group('HostResolution', () {
    test('separates A/AAAA, filters link-local and deduplicates', () async {
      final endpoint = DirectEndpoint.parse('desktop.example.test');
      final resolution = await HostResolution.resolve(
        endpoint,
        lookup: (_) async => [
          InternetAddress('fe80::1'),
          InternetAddress('2001:db8::10'),
          InternetAddress('10.0.0.110'),
          InternetAddress('10.0.0.110'),
          InternetAddress('2001:db8::10'),
        ],
      );
      expect(resolution.ipv4, ['10.0.0.110']);
      expect(resolution.ipv6, ['2001:db8::10']);
      expect(resolution.ipv4Label, 'A 10.0.0.110');
      expect(resolution.ipv6Label, 'AAAA 2001:db8::10');
      expect(resolution.summary, '解析结果 · A 10.0.0.110 · AAAA 2001:db8::10');
      expect(resolution.ipFamilyLabel, 'IPv4 + IPv6 双栈');
      expect(resolution.preferredAddress, '10.0.0.110');
    });

    test('handles IP literals without DNS and reports missing/error', () async {
      var lookupCalled = false;
      final literal = await HostResolution.resolve(
        DirectEndpoint.parse('127.0.0.1'),
        lookup: (_) async {
          lookupCalled = true;
          return [];
        },
      );
      expect(lookupCalled, isFalse);
      expect(literal.ipv4, ['127.0.0.1']);
      expect(literal.ipv6, isEmpty);
      expect(literal.summary, '解析结果 · A 127.0.0.1 · AAAA 无');
      expect(literal.ipFamilyLabel, 'IPv4');

      expect(
        () => HostResolution.resolve(
          DirectEndpoint.parse('desktop.example.test'),
          lookup: (_) async => [],
        ),
        throwsA(isA<FormatException>().having((e) => e.message, 'message', contains('未找到 A/AAAA'))),
      );
      expect(
        () => HostResolution.resolve(
          DirectEndpoint.parse('desktop.example.test'),
          lookup: (_) async => throw const SocketException('network down'),
        ),
        throwsA(isA<FormatException>().having((e) => e.message, 'message', contains('DNS 解析失败'))),
      );
    });
  });

  group('SHA-256 and fingerprint/TOFU', () {
    test('sha256 matches known vectors', () {
      expect(
        sha256Hex(const []),
        'e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855',
      );
      expect(
        sha256Hex(utf8.encode('abc')),
        'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad',
      );
      expect(
        sha256Hex(utf8.encode('abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq')),
        '248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1',
      );
    });

    test('normalizes and groups fingerprints', () {
      const fingerprint =
          'fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229';
      final normalized = normalizeFingerprint(
        'FC:DA:CA:0A:63:35:34:5E:BB:F4:ED:0B:10:A3:35:08:'
        'F8:9E:BE:5A:82:BC:D4:E2:D2:AC:28:4D:44:FA:E2:29',
      );
      expect(normalized, fingerprint);
      expect(fingerprintRows(normalized), [
        'fcdaca0a 6335345e bbf4ed0b 10a33508',
        'f89ebe5a 82bcd4e2 d2ac284d 44fae229',
      ]);
      expect(() => normalizeFingerprint('not-a-fingerprint'), throwsFormatException);
      expect(() => normalizeFingerprint('zz' * 32), throwsFormatException);
    });

    test('evaluates TOFU firstSeen/trusted/mismatch', () {
      const hostKey = 'desktop.example.test:8443';
      const fingerprint =
          'fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229';
      expect(
        evaluateTofu(trusted: {}, hostKey: hostKey, fingerprint: fingerprint),
        TofuStatus.firstSeen,
      );
      final trusted = <String, String>{hostKey: fingerprint};
      expect(
        evaluateTofu(
          trusted: trusted,
          hostKey: hostKey,
          fingerprint: fingerprint.toUpperCase(),
        ),
        TofuStatus.trusted,
      );
      expect(
        evaluateTofu(
          trusted: trusted,
          hostKey: hostKey,
          fingerprint: 'a' * 64,
        ),
        TofuStatus.mismatch,
      );
    });
  });

  group('DirectTrustStore', () {
    late Directory tempDir;

    setUp(() {
      tempDir = Directory.systemTemp.createTempSync('mz-trust-test-');
    });

    tearDown(() {
      if (tempDir.existsSync()) tempDir.deleteSync(recursive: true);
    });

    test('file store persists normalized fingerprints across reloads', () {
      final path =
          '${tempDir.path}${Platform.pathSeparator}nested${Platform.pathSeparator}direct-trust.json';
      final store = FileDirectTrustStore(path);
      const hostKey = 'desktop.example.test:8443';
      const fingerprint =
          'fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229';
      expect(store.load(), isEmpty);

      store.save({hostKey: fingerprint.toUpperCase()});
      expect(FileDirectTrustStore(path).load(), {hostKey: fingerprint});
      final decoded =
          jsonDecode(File(path).readAsStringSync()) as Map<String, dynamic>;
      expect(decoded['version'], 1);
      expect((decoded['hosts'] as Map)[hostKey], fingerprint);

      // 覆盖保存后旧记录被移除。
      store.save({});
      expect(FileDirectTrustStore(path).load(), isEmpty);
    });

    test('file store fails closed on corrupt files and invalid entries', () {
      final path = '${tempDir.path}${Platform.pathSeparator}direct-trust.json';
      final store = FileDirectTrustStore(path);
      File(path).writeAsStringSync('{not json');
      expect(store.load(), isEmpty);

      File(path).writeAsStringSync(
        jsonEncode({
          'version': 1,
          'hosts': {
            'good.example.test:8443':
                'FC:DA:CA:0A:63:35:34:5E:BB:F4:ED:0B:10:A3:35:08:'
                'F8:9E:BE:5A:82:BC:D4:E2:D2:AC:28:4D:44:FA:E2:29',
            'bad.example.test:8443': 'not-a-fingerprint',
            '': 'a' * 64,
            'bad-value.example.test:8443': 42,
          },
        }),
      );
      final loaded = store.load();
      expect(loaded.keys.toList(), ['good.example.test:8443']);
      expect(
        loaded['good.example.test:8443'],
        'fcdaca0a6335345ebbf4ed0b10a33508f89ebe5a82bcd4e2d2ac284d44fae229',
      );

      // 非法指纹不会写入文件。
      store.save({'bad.example.test:8443': 'zz'});
      expect(FileDirectTrustStore(path).load(), isEmpty);
    });

    test('memory store copies maps in and out', () {
      final store = MemoryDirectTrustStore({'a:1': 'a' * 64});
      final loaded = store.load();
      loaded['b:2'] = 'b' * 64;
      expect(store.load().keys.toList(), ['a:1']);
      store.save({'c:3': 'c' * 64});
      expect(store.load(), {'c:3': 'c' * 64});
    });

    test('default path points to direct-trust.json under user config dir', () {
      final path = defaultDirectTrustFilePath();
      expect(path, isNotNull);
      expect(path, endsWith('direct-trust.json'));
      expect(defaultDirectTrustStore(), isA<DirectTrustStore>());
    });
  });
}
