import 'dart:async';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/design/design.dart';
import 'package:godothub/ui/reusables/path_field.dart';
import 'package:material_ui/material_ui.dart';

import 'i18n_setup.dart';

/// Holds every asynchronous file-type lookup until the test answers it, standing in for a slow share.
final class _SlowShare extends IOOverrides {
  final pending = <Completer<FileSystemEntityType>>[];

  @override
  Future<FileSystemEntityType> fseGetType(String path, bool followLinks) {
    final answer = Completer<FileSystemEntityType>();
    pending.add(answer);
    return answer.future;
  }
}

void main() {
  setUp(setUpTestI18n);

  late _SlowShare share;
  late TextEditingController controller;
  late List<String> committed;
  late List<String> submitted;

  setUp(() {
    share = _SlowShare();
    IOOverrides.global = share;
    controller = TextEditingController();
    committed = [];
    submitted = [];
  });
  tearDown(() => IOOverrides.global = null);

  Future<void> pump(WidgetTester tester, {bool clearOnCommit = false, GhPathPicker? pick}) => tester.pumpWidget(
    MaterialApp(
      theme: GhTheme.defaults().toThemeData(),
      home: Scaffold(
        body: GhPathField(
          controller: controller,
          kind: GhPathKind.folder,
          clearOnCommit: clearOnCommit,
          pick: pick,
          onCommitted: committed.add,
          onSubmitted: submitted.add,
        ),
      ),
    ),
  );

  Future<void> enter(WidgetTester tester, String text) async {
    await tester.enterText(find.byType(TextField), text);
    await tester.testTextInput.receiveAction(TextInputAction.done);
    await tester.pump();
  }

  testWidgets('text typed while a network check is pending is not overwritten by it', (tester) async {
    await pump(tester, clearOnCommit: true);
    await enter(tester, r'\\srv\share\a');
    await tester.enterText(find.byType(TextField), r'\\srv\share\a\sub');
    share.pending.single.complete(FileSystemEntityType.directory);
    await tester.pumpAndSettle();
    expect(controller.text, r'\\srv\share\a\sub');
    expect(committed, isEmpty);
    expect(submitted, isEmpty);
  }, skip: !Platform.isWindows);

  testWidgets('moving the caret does not cancel a pending check', (tester) async {
    await pump(tester);
    await enter(tester, r'\\srv\share\a');
    controller.selection = const TextSelection.collapsed(offset: 2);
    share.pending.single.complete(FileSystemEntityType.directory);
    await tester.pumpAndSettle();
    expect(committed, [r'\\srv\share\a']);
    expect(submitted, [r'\\srv\share\a']);
  }, skip: !Platform.isWindows);

  testWidgets('the first change to a prefilled field cancels its pending check', (tester) async {
    controller.text = r'\\dead\share';
    await tester.pumpWidget(
      MaterialApp(
        theme: GhTheme.defaults().toThemeData(),
        home: Scaffold(
          body: GhPathField(controller: controller, kind: GhPathKind.folder, showErrors: true),
        ),
      ),
    );
    controller.text = Directory.systemTemp.path;
    share.pending.single.complete(FileSystemEntityType.notFound);
    await tester.pumpAndSettle();
    expect(find.text('No folder exists at this path.'), findsNothing);
  }, skip: !Platform.isWindows);

  testWidgets('a late failure does not mark a picked folder as missing', (tester) async {
    final picked = Directory.systemTemp.path;
    await pump(tester, pick: () async => picked);
    await enter(tester, r'\\dead\share');
    await tester.tap(find.byKey(const ValueKey('path-browse')));
    await tester.pump();
    for (final answer in share.pending) {
      if (!answer.isCompleted) answer.complete(FileSystemEntityType.notFound);
    }
    await tester.pumpAndSettle();
    expect(controller.text, picked);
    expect(find.text('No folder exists at this path.'), findsNothing);
  }, skip: !Platform.isWindows);
}
