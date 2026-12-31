import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/console/console_request.dart';
import 'package:godothub/logic/settings_copy.dart';
import 'package:godothub/modals/project_build_modal.dart';
import 'package:godothub/src/rust/api/dto.dart' as dto;
import 'package:godothub/src/rust/api/types.dart';
import 'package:godothub/src/ui_prefs.dart';
import 'package:godothub/state/app_signals.dart';
import 'package:godothub/titlebar/providers.dart' show openConsoleSignal;
import 'package:godothub/ui/core/i18n.dart';
import 'package:godothub/ui/reusables/modal_kit.dart';

import '../projects/project_actions_test.dart' show demo, openModal, settle;
import '../support/fake_rust.dart';
import '../ui/i18n_setup.dart';
import '../titlebar_test.dart' show baseSettings;

void main() {
  late FakeRustApi rust;
  final pushed = <String>[];
  setUp(setUpTestI18n);
  setUp(() {
    pushed.clear();
    UiPrefsStore.instance = UiPrefsStore(MemoryUiPrefsBackend());
    rust = installFakeRust()
      ..on(
        'crateApiDtoGetProjectExportPresets',
        ({required String id}) async => const dto.ExportCatalog(
          versionTag: '4.3',
          presets: [
            dto.ExportPreset(id: 0, name: 'Windows', platform: 'Windows Desktop', outputPath: 'C:/out/demo.exe', missingTemplates: []),
          ],
        ),
      )
      ..on('crateApiToolRunnerListProjectTools', ({required String id}) async => const <ProjectTool>[])
      ..on('crateApiExportRunnerIsExportPlaying', ({required String runId}) async => false)
      ..on(
        'crateApiExportRunnerGetProjectExports',
        ({required String id}) async => [
          ExportRun(
            id: 'run1',
            projectId: 'p1',
            projectName: 'Demo',
            presetName: 'Windows',
            outputPath: 'C:/out/demo.exe',
            status: 'succeeded',
            startedAtMs: BigInt.zero,
          ),
        ],
      )
      ..on('crateApiItchPushExportToItch', ({
        required String runId,
        required String target,
        required String channel,
        String? version,
      }) async {
        pushed.add('$runId $target:$channel $version');
        return 'tool:p1:itch';
      });
  });

  void preview({String? butler = 'C:/butler/butler.exe'}) => rust.on(
    'crateApiItchPreviewItchUpload',
    ({required String runId}) async => ItchPreview(
      path: 'C:/out',
      isFolder: true,
      items: 2,
      version: '1.2.0',
      platform: 'Windows Desktop',
      suggestedChannel: 'windows',
      butler: butler,
      signedIn: true,
    ),
  );

  Future<void> open(WidgetTester tester, {bool enabled = true}) => openModal(
    tester,
    (close) => ProjectBuildModal(project: demo, onClose: close),
    settings: copySettings(baseSettings, setupComplete: true, itchEnabled: enabled),
  );

  testWidgets('the upload action is hidden until the setting is on', (tester) async {
    await open(tester, enabled: false);
    expect(find.text(ghTr('build_export.itch_upload')), findsNothing);
  });

  testWidgets('nothing is pushed before the confirm, then exactly what was shown, and it is remembered', (tester) async {
    preview();
    await open(tester);
    await tester.tap(find.text(ghTr('build_export.itch_upload')));
    await settle(tester);
    expect(find.text('C:/out'), findsOneWidget);
    expect(find.text(ghTr('build_export.itch_version', args: {'version': '1.2.0'})), findsOneWidget);

    final confirm = find.widgetWithText(GhOutlineAction, ghTr('build_export.itch_confirm'));
    expect(tester.widget<GhOutlineAction>(confirm).onPressed, isNull);
    await tester.enterText(find.byKey(const ValueKey('itch-target')), '--help');
    await settle(tester);
    expect(tester.widget<GhOutlineAction>(confirm).onPressed, isNull);
    await tester.enterText(find.byKey(const ValueKey('itch-target')), 'someone/demo');
    await settle(tester);
    expect(find.text(ghTr('build_export.itch_summary', args: {'target': 'someone/demo:windows'})), findsOneWidget);
    expect(pushed, isEmpty);

    final opened = <ConsoleRequest>[];
    AppSignals.on(openConsoleSignal).listen((signal) => opened.add(ConsoleRequest.from(signal.detail)!));
    await tester.tap(confirm);
    await settle(tester);
    expect(pushed, ['run1 someone/demo:windows 1.2.0']);
    expect(opened.single.newRun, isTrue, reason: 'the upload keeps one console id across runs');
    expect(UiPrefsStore.instance.getItem('itch_upload:p1'), contains('someone/demo'));

    await open(tester);
    await tester.tap(find.text(ghTr('build_export.itch_upload')));
    await settle(tester);
    expect(find.text(ghTr('build_export.itch_summary', args: {'target': 'someone/demo:windows'})), findsOneWidget);
    expect(pushed, hasLength(1));
  });

  testWidgets('running a tool opens its console as a new run', (tester) async {
    rust
      ..on(
        'crateApiToolRunnerListProjectTools',
        ({required String id}) async => const [ProjectTool(id: 'gdlint', kind: 'lint', available: true)],
      )
      ..on('crateApiToolRunnerRunProjectTool', ({required String id, required String tool}) async => 'tool:p1:gdlint');
    await open(tester);
    final opened = <ConsoleRequest>[];
    AppSignals.on(openConsoleSignal).listen((signal) => opened.add(ConsoleRequest.from(signal.detail)!));
    await tester.ensureVisible(find.text(ghTr('build_export.tool_run')));
    await tester.tap(find.text(ghTr('build_export.tool_run')));
    await settle(tester);
    expect((opened.single.id, opened.single.newRun), ('tool:p1:gdlint', true));
  });

  testWidgets('a missing butler is reported and cannot be confirmed', (tester) async {
    preview(butler: null);
    await open(tester);
    await tester.tap(find.text(ghTr('build_export.itch_upload')));
    await settle(tester);
    expect(find.text(ghTr('build_export.itch_missing_butler')), findsOneWidget);
    expect(find.text(ghTr('build_export.itch_get_butler')), findsOneWidget);
    await tester.enterText(find.byKey(const ValueKey('itch-target')), 'someone/demo');
    await settle(tester);
    expect(tester.widget<GhOutlineAction>(find.widgetWithText(GhOutlineAction, ghTr('build_export.itch_confirm'))).onPressed, isNull);
  });
}
