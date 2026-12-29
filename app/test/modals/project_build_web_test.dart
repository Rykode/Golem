import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/api/opener.dart';
import 'package:godothub/modals/project_build_modal.dart';
import 'package:godothub/src/rust/api/dto.dart' as dto;
import 'package:godothub/src/rust/api/types.dart';
import 'package:godothub/ui/core/i18n.dart';

import '../projects/project_actions_test.dart' show demo, openModal, settle;
import '../support/fake_rust.dart';
import '../ui/i18n_setup.dart';

void main() {
  late FakeRustApi rust;
  final opened = <String>[];
  setUp(setUpTestI18n);
  setUp(() {
    opened.clear();
    OpenerApi.debugOpenUrl = (url) async => opened.add(url);
    rust = installFakeRust()
      ..on(
        'crateApiDtoGetProjectExportPresets',
        ({required String id}) async => const dto.ExportCatalog(
          versionTag: '4.3',
          presets: [dto.ExportPreset(id: 0, name: 'Web', platform: 'Web', outputPath: 'C:/out/demo.html', missingTemplates: [])],
        ),
      )
      ..on('crateApiToolRunnerListProjectTools', ({required String id}) async => const <ProjectTool>[]);
  });
  tearDown(() => OpenerApi.debugOpenUrl = null);

  void withRun(String outputPath, [String status = 'succeeded']) => rust.on(
    'crateApiExportRunnerGetProjectExports',
    ({required String id}) async => [
      ExportRun(
        id: 'run1',
        projectId: 'p1',
        projectName: 'Demo',
        presetName: 'Web',
        outputPath: outputPath,
        status: status,
        startedAtMs: BigInt.zero,
      ),
    ],
  );

  testWidgets('a Web export can be played in the browser and the server stopped', (tester) async {
    var playing = false;
    withRun('C:/out/demo.html');
    rust
      ..on('crateApiExportRunnerIsExportPlaying', ({required String runId}) async => playing)
      ..on('crateApiExportRunnerPlayExportInBrowser', ({required String runId}) async {
        playing = true;
        return 'http://127.0.0.1:5000/';
      })
      ..on('crateApiExportRunnerStopWebPlay', () async => playing = false);
    await openModal(tester, (close) => ProjectBuildModal(project: demo, onClose: close));
    expect(find.text(ghTr('build_export.stop_web')), findsNothing);

    await tester.tap(find.text(ghTr('build_export.play_web')));
    await settle(tester);
    expect(opened, ['http://127.0.0.1:5000/']);
    expect(find.text(ghTr('build_export.web_playing_hint')), findsOneWidget);

    await tester.tap(find.text(ghTr('build_export.stop_web')));
    await settle(tester);
    expect(rust.callCount('crateApiExportRunnerStopWebPlay'), 1);
    expect(find.text(ghTr('build_export.stop_web')), findsNothing);
  });

  testWidgets('a reopened dialog offers to stop a running server', (tester) async {
    withRun('C:/out/demo.html');
    rust.on('crateApiExportRunnerIsExportPlaying', ({required String runId}) async => true);
    await openModal(tester, (close) => ProjectBuildModal(project: demo, onClose: close));
    expect(find.text(ghTr('build_export.stop_web')), findsOneWidget);
  });

  testWidgets('the server can still be stopped after a later export fails', (tester) async {
    withRun('C:/out/demo.html', 'failed');
    rust.on('crateApiExportRunnerIsExportPlaying', ({required String runId}) async => true);
    await openModal(tester, (close) => ProjectBuildModal(project: demo, onClose: close));
    expect(find.text(ghTr('build_export.stop_web')), findsOneWidget);
    expect(find.text(ghTr('build_export.play_web')), findsNothing);
  });

  testWidgets('other exports have no play button', (tester) async {
    withRun('C:/out/demo.exe');
    await openModal(tester, (close) => ProjectBuildModal(project: demo, onClose: close));
    expect(find.text(ghTr('build_export.open_folder')), findsOneWidget);
    expect(find.text(ghTr('build_export.play_web')), findsNothing);
    expect(find.text(ghTr('build_export.stop_web')), findsNothing);
  });
}
