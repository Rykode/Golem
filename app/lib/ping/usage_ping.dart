import 'dart:async';
import 'dart:convert';
import 'dart:io';

import 'package:flutter/foundation.dart' show kReleaseMode;

import '../api/updater.dart' show appBuildVersion;
import '../build_switches.dart';
import '../src/ui_prefs.dart';
import '../survey/survey.dart' show surveyPlatform;

// The anonymous daily ping (workers/ping). It carries no ID: the dates that decide the two
// "first" flags stay on this computer.
const pingEndpoint = 'https://golem-ping.rayyanaziz76.workers.dev';
const pingOffKey = 'usage_ping_off';
const pingDayKey = 'usage_ping_day';
const pingInterval = Duration(hours: 1);
const pingTimeout = Duration(seconds: 10);

/// The off switch, shared by onboarding and Settings.
void setPingEnabled(bool on, [UiPrefsStore? prefs]) {
  final store = prefs ?? UiPrefsStore.instance;
  on ? store.removeItem(pingOffKey) : store.setItem(pingOffKey, '1');
}

Future<void> postPing(Map<String, Object?> payload, {String endpoint = pingEndpoint, Duration timeout = pingTimeout}) async {
  final client = HttpClient()..connectionTimeout = timeout;
  try {
    final request = await client.postUrl(Uri.parse('$endpoint/ping')).timeout(timeout);
    request.headers.contentType = ContentType.json;
    request.add(utf8.encode(jsonEncode(payload)));
    final response = await request.close().timeout(timeout);
    await response.drain<void>().timeout(timeout);
    if (response.statusCode < 200 || response.statusCode >= 300) throw HttpException('The ping server answered ${response.statusCode}.');
  } finally {
    client.close(force: true);
  }
}

class UsagePing {
  UsagePing({
    required this.ready,
    required this.version,
    UiPrefsStore? prefs,
    DateTime Function()? now,
    Future<void> Function(Map<String, Object?> payload)? send,
    String? platform,
    // A release build made without APP_VERSION is someone's own build, not a released app.
    this.release = kReleaseMode && appBuildVersion != '',
    this.switches = testBuildSwitches,
  }) : _prefs = prefs ?? UiPrefsStore.instance,
       _now = now ?? DateTime.now,
       _send = send ?? postPing,
       _platform = platform ?? surveyPlatform();

  /// False until first-run setup is finished, so nothing is sent before the off switch can be seen.
  final Future<bool> Function() ready;
  final Future<String?> Function() version;
  final bool release;
  final List<String> switches;
  final UiPrefsStore _prefs;
  final DateTime Function() _now;
  final Future<void> Function(Map<String, Object?> payload) _send;
  final String _platform;
  Timer? _timer;
  bool _busy = false;

  /// Development and test builds are not users.
  bool get _counts => release && switches.isEmpty;

  void start() {
    if (!_counts || _timer != null) return;
    _timer = Timer.periodic(pingInterval, (_) => unawaited(check()));
    unawaited(check());
  }

  void stop() {
    _timer?.cancel();
    _timer = null;
  }

  /// Sends today's ping if it is still due. A failure says nothing and is tried again later.
  Future<void> check() async {
    if (!_counts || _busy) return;
    _busy = true;
    try {
      if (_prefs.getItem(pingOffKey) != null || !await ready()) return;
      final today = _now().toUtc().toIso8601String().substring(0, 10);
      final last = _prefs.getItem(pingDayKey);
      if (last == today) return;
      final appVersion = await version() ?? '';
      await _send({
        'v': 1,
        'first': last == null,
        'month': last == null || !last.startsWith(today.substring(0, 7)),
        'platform': _platform,
        'appVersion': appVersion.isEmpty ? 'unknown' : appVersion,
      });
      _prefs.setItem(pingDayKey, today);
      await _prefs.flush();
    } catch (_) {
    } finally {
      _busy = false;
    }
  }
}
