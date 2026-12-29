import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/ping/usage_ping.dart';
import 'package:godothub/src/ui_prefs.dart';

void main() {
  late UiPrefsStore prefs;
  late List<Map<String, Object?>> sent;
  late DateTime now;
  var ready = true;
  var fail = false;

  setUp(() {
    prefs = UiPrefsStore(MemoryUiPrefsBackend());
    sent = [];
    now = DateTime.utc(2027, 1, 5, 12);
    ready = true;
    fail = false;
  });

  UsagePing ping({bool release = true, List<String> switches = const []}) => UsagePing(
    prefs: prefs,
    now: () => now,
    ready: () async => ready,
    version: () async => '1.6.9',
    platform: 'windows',
    release: release,
    switches: switches,
    send: (payload) async {
      if (fail) throw const HttpException('down');
      sent.add(payload);
    },
  );

  test('the first ping says it is the first, with the OS and app version and nothing else', () async {
    await ping().check();
    expect(sent, [
      {'v': 1, 'first': true, 'month': true, 'platform': 'windows', 'appVersion': '1.6.9'},
    ]);
  });

  test('sends once a day, and marks the month only on its first ping', () async {
    final service = ping();
    await service.check();
    now = DateTime.utc(2027, 1, 5, 23, 59);
    await service.check();
    expect(sent, hasLength(1));
    now = DateTime.utc(2027, 1, 6);
    await service.check();
    expect(sent.last['first'], false);
    expect(sent.last['month'], false);
    now = DateTime.utc(2027, 2, 1);
    await service.check();
    expect(sent.last['month'], true);
  });

  test('a day starts at midnight UTC whatever the local clock says', () async {
    final service = ping();
    now = DateTime.utc(2027, 1, 5, 23, 30).toLocal();
    await service.check();
    now = DateTime.utc(2027, 1, 6, 0, 30).toLocal();
    await service.check();
    expect(sent, hasLength(2));
  });

  test('a failed send is tried again and still counts as the first', () async {
    final service = ping();
    fail = true;
    await service.check();
    fail = false;
    await service.check();
    expect(sent.single['first'], true);
  });

  test('nothing is sent when turned off, before setup, in debug builds or in test builds', () async {
    prefs.setItem(pingOffKey, '1');
    await ping().check();
    prefs.removeItem(pingOffKey);
    ready = false;
    await ping().check();
    ready = true;
    await ping(release: false).check();
    await ping(switches: ['GODOTHUB-TEST-SWITCH:GODOTHUB_BENCH']).check();
    expect(sent, isEmpty);
    expect(prefs.getItem(pingDayKey), isNull);
  });

  test('two checks at once send one ping', () async {
    final service = ping();
    await Future.wait([service.check(), service.check()]);
    expect(sent, hasLength(1));
  });

  testWidgets('start checks now and then every hour until stopped', (tester) async {
    // Made inside the test's fake zone, so tester.pump can finish its writes.
    prefs = UiPrefsStore(MemoryUiPrefsBackend());
    final service = ping()..start();
    await tester.pump();
    expect(sent, hasLength(1));
    now = DateTime.utc(2027, 1, 6);
    await tester.pump(const Duration(hours: 1));
    expect(sent, hasLength(2));
    service.stop();
    now = DateTime.utc(2027, 1, 7);
    await tester.pump(const Duration(hours: 2));
    expect(sent, hasLength(2));
  });

  testWidgets('a debug build starts no timer', (tester) async {
    // The test fails on its own if a timer is left pending.
    ping(release: false).start();
  });

  test('postPing gives up on an answer that never finishes', () async {
    final faked = HttpOverrides.current;
    HttpOverrides.global = null;
    addTearDown(() => HttpOverrides.global = faked);
    final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(server.close);
    // Once only: a second write would count towards the promised ten bytes.
    var answered = false;
    server.listen(
      (socket) => socket.listen((_) {
        if (answered) return;
        answered = true;
        socket.write('HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nab');
      }),
    );
    await expectLater(
      postPing({'v': 1}, endpoint: 'http://127.0.0.1:${server.port}', timeout: const Duration(seconds: 1)),
      throwsA(isA<TimeoutException>()),
    );
  }, timeout: const Timeout(Duration(seconds: 15)));

  test('postPing sends JSON to /ping and fails on an error answer', () async {
    // The widget test binding fakes every HttpClient; this one has to reach the local server.
    final faked = HttpOverrides.current;
    HttpOverrides.global = null;
    addTearDown(() => HttpOverrides.global = faked);
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));
    final seen = <String>[];
    var status = 204;
    server.listen((request) async {
      final body = await utf8.decoder.bind(request).join();
      seen.add('${request.method} ${request.uri.path} ${request.headers.contentType?.mimeType} $body');
      request.response.statusCode = status;
      await request.response.close();
    });
    final endpoint = 'http://127.0.0.1:${server.port}';
    await postPing({'v': 1}, endpoint: endpoint);
    expect(seen.single, 'POST /ping application/json {"v":1}');
    status = 500;
    await expectLater(postPing({'v': 1}, endpoint: endpoint), throwsA(isA<HttpException>()));
  });
}
