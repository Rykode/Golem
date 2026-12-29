import 'dart:convert';

import '../src/rust/api/itch.dart' as rust;
import '../src/rust/api/native.dart' as native;
import '../src/rust/api/types.dart' as types;
import '../src/ui_prefs.dart';

const String butlerDocsUrl = 'https://itch.io/docs/butler/';

/// The itch.io project and the channel per export preset last uploaded from a project.
typedef ItchRemembered = ({String target, Map<String, String> channels});

abstract final class ItchApi {
  static Future<String?> findButler(String? chosen) => rust.findButler(chosen: chosen);

  static Future<String?> pickButler() => native.pickProgramFile();

  static Future<types.ItchPreview> preview(String runId) => rust.previewItchUpload(runId: runId);

  /// Starts `butler push` and returns its console id.
  static Future<String> push(String runId, String target, String channel, String? version) =>
      rust.pushExportToItch(runId: runId, target: target, channel: channel, version: version);

  static String _key(String projectId) => 'itch_upload:$projectId';

  static ItchRemembered remembered(String projectId) {
    try {
      final data = jsonDecode(UiPrefsStore.instance.getItem(_key(projectId)) ?? '') as Map<String, dynamic>;
      return (target: data['target'] as String, channels: Map<String, String>.from(data['channels'] as Map));
    } catch (_) {
      return (target: '', channels: const {});
    }
  }

  static void remember(String projectId, String preset, String target, String channel) {
    final channels = {...remembered(projectId).channels, preset: channel};
    UiPrefsStore.instance.setItem(_key(projectId), jsonEncode({'target': target, 'channels': channels}));
  }
}
