import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/modals/project_crash_modal.dart';
import 'package:godothub/ui/core/i18n.dart';
import 'package:godothub/ui/feedback/toast.dart';

import '../projects/project_actions_test.dart' as base;
import '../ui/i18n_setup.dart';
import 'modal_test_helpers.dart';

void main() {
  setUpAll(() async {
    await base.loadFont('Inter', ['assets/fonts/inter-latin.ttf']);
  });
  setUp(setUpTestI18n);

  testWidgets('names the run and offers the console, the log and a to-do', (tester) async {
    String? copied;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.setData') copied = (call.arguments as Map)['text'] as String;
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
    var consoles = 0;
    var todos = 0;
    await open(
      tester,
      (close) => ProjectCrashModal(
        name: 'Game',
        code: '0xC0000005',
        log: 'ERROR: boom',
        onClose: close,
        onAddTodo: () async => todos++,
        onOpenConsole: () => consoles++,
      ),
    );
    final summary = ghTr('project_crash_desc', args: {'name': 'Game', 'code': '0xC0000005'});
    expect(find.text(summary), findsOneWidget);
    await tester.tap(find.text(ghTr('project_crash_open_console')));
    expect(consoles, 1);
    await tester.tap(find.text(ghTr('project_crash_copy_log')));
    await tester.pump();
    expect(copied, '$summary\n\nERROR: boom');
    await tester.tap(find.text(ghTr('project_crash_add_todo')));
    await tester.pump();
    // A second tap adds nothing.
    await tester.tap(find.text(ghTr('project_crash_add_todo')));
    await tester.pump();
    expect(todos, 1);
    ghToasts.clear();
    await tester.pumpAndSettle();
  });

  testWidgets('without a console log there is only the to-do', (tester) async {
    await open(tester, (close) => ProjectCrashModal(name: 'Game', code: '1', onClose: close, onAddTodo: () async {}));
    expect(find.text(ghTr('project_crash_add_todo')), findsOneWidget);
    expect(find.text(ghTr('project_crash_open_console')), findsNothing);
    expect(find.text(ghTr('project_crash_copy_log')), findsNothing);
  });
}
