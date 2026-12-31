import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/logic/ansi.dart';
import 'package:godothub/logic/console_log.dart';
import 'package:godothub/modals/bug_report_modal.dart';
import 'package:godothub/settings/categories/appearance_settings.dart';
import 'package:godothub/src/rust/api/types.dart';
import 'package:godothub/state/settings.dart';
import 'package:godothub/state/task_tray.dart';

ConsoleLine _line(String text) => ConsoleLine(seq: BigInt.zero, stream: ConsoleStream.stdout, text: text);

void main() {
  test('a coloured error line is still an error', () {
    expect(classifyConsoleLine(_line('\x1b[31mERROR: broke\x1b[0m')), ConsoleLevel.error);
  });

  test('a coloured stack frame follows its error', () {
    final entries = annotateConsoleLines([_line('ERROR: broke'), _line('\x1b[90m   at: f (a.gd:1)\x1b[0m')]);
    expect(entries.last.level, ConsoleLevel.error);
  });

  test('an underline colour does not run its arguments as styles', () {
    expect(parseAnsi('\x1b[58;5;1mx').single, const AnsiSpan(text: 'x'));
  });

  test('a paused task cannot be cleared', () {
    expect(TaskStatus.paused.dismissible, isFalse);
  });

  test('resetting appearance restores the default entrance', () {
    expect(withAppearanceReset(defaultSettings).viewEntrance, defaultSettings.viewEntrance);
  });

  test('a long title is not cut in the middle of an emoji', () {
    final url = bugReportIssueUrl('${'a' * 71}\u{1F600}', '', '');
    expect(Uri.parse(url).queryParameters['title'], 'a' * 71);
  });
}
