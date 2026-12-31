import 'package:flutter_test/flutter_test.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:godothub/api/events.dart';
import 'package:godothub/i18n/i18n.dart';
import 'package:godothub/shell/app_shell.dart';
import 'package:godothub/src/rust/api/types.dart';
import 'package:godothub/src/ui_prefs.dart';
import 'package:godothub/state/task_tray.dart';
import 'package:godothub/ui/feedback/confirm_dialog.dart';
import 'package:godothub/window/quit_guard.dart';

import '../support/fake_rust.dart';
import '../ui/i18n_setup.dart';
import 'app_shell_test.dart' show fakeBackend, pumpShell, shellSettings;
import 'app_shell_test.dart' as shell;

final _export = ExportRun(
  id: 'x1',
  projectId: 'p',
  projectName: 'Alpha',
  presetName: 'Windows',
  outputPath: 'C:/out/a.exe',
  status: 'running',
  startedAtMs: BigInt.zero,
);

void main() {
  setUp(setUpTestI18n);
  setUp(() {
    shell.rust = installFakeRust();
    shell.prefs = UiPrefsStore(MemoryUiPrefsBackend());
    UiPrefsStore.instance = shell.prefs;
    fakeBackend();
  });

  TaskTrayNotifier tray(WidgetTester tester) =>
      ProviderScope.containerOf(tester.element(find.byType(AppShell))).read(taskTrayProvider.notifier);

  const clone = TrayTask(id: 'clone-1', type: TaskType.cloneRepo, label: 'Cloning', status: TaskStatus.running);

  testWidgets('quitting over a running task asks first, and cancelling keeps the app open', (tester) async {
    await pumpShell(tester, shellSettings());
    expect(quitConfirm, isNotNull);
    expect(await quitConfirm!(), isTrue);
    expect(find.byType(GhConfirmDialog), findsNothing);

    tray(tester).registerTask(clone);
    for (final (label, expected) in [(t.common.cancel, false), (t.common.quit_anyway, true)]) {
      final answer = quitConfirm!();
      await tester.pumpAndSettle();
      expect(find.byType(GhConfirmDialog), findsOneWidget);
      // A second close while the question is open neither stacks a dialog nor quits.
      expect(await quitConfirm!(), isFalse);
      await tester.tap(find.text(label));
      await tester.pumpAndSettle();
      expect(await answer, expected);
    }
  });

  testWidgets('a running export counts as unfinished work and a scan does not', (tester) async {
    await pumpShell(tester, shellSettings());
    tray(tester).registerTask(const TrayTask(id: 'scan-projects', type: TaskType.scanProjects, label: 'Scan', status: TaskStatus.running));
    expect(await quitConfirm!(), isTrue);

    shell.rust.emit(AppEvent(kind: AppEventKind.exportStarted, name: '', json: 'null', exportRun: _export));
    await tester.pump();
    final answer = quitConfirm!();
    await tester.pumpAndSettle();
    await tester.tap(find.text(t.common.cancel));
    await tester.pumpAndSettle();
    expect(await answer, isFalse);

    shell.rust.emit(AppEvent(kind: AppEventKind.exportFinished, name: '', json: 'null', exportRun: _export));
    await tester.pump();
    expect(await quitConfirm!(), isTrue);
  });
}
