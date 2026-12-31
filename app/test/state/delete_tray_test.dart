import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/state/task_tray.dart';

import '../support/fake_rust.dart';
import '../support/tray.dart';
import '../ui/i18n_setup.dart';

void main() {
  late ProviderContainer container;

  setUp(() {
    setUpTestI18n();
    installFakeRust();
  });

  TaskTrayNotifier start() {
    container = ProviderContainer();
    addTearDown(container.dispose);
    container.listen(taskTrayProvider, (_, _) {});
    return container.read(taskTrayProvider.notifier);
  }

  TrayTask only() => container.read(taskTrayProvider).single;

  testWidgets('a deletion shows as running, then finished, then leaves the tray', (tester) async {
    final tray = start();
    final gate = Completer<int>();
    final done = tray.trackRemoval(id: 'x', name: 'Arena', action: () => gate.future);
    expect(only().type, TaskType.delete);
    expect(trayRowsOf(container), ['running Deleting Arena']);
    expect(container.read(taskTrayActiveCountProvider), 1);

    gate.complete(7);
    expect(await done, 7);
    expect(trayRowsOf(container), ['completed Deleted Arena']);

    await tester.pump(taskCompletedRemovalDelay);
    expect(container.read(taskTrayProvider), isEmpty);
  });

  testWidgets('a failed deletion keeps the error, rethrows, and leaves the tray later', (tester) async {
    final tray = start();
    await expectLater(
      tray.trackRemoval(id: 'x', name: 'Arena', action: () async => throw 'folder is in use'),
      throwsA('folder is in use'),
    );
    expect(trayRowsOf(container), ["error Couldn't delete Arena"]);
    expect(only().errorMessage, 'folder is in use');

    await tester.pump(taskErrorRemovalDelay);
    expect(container.read(taskTrayProvider), isEmpty);
  });

  testWidgets('trying again drops the earlier error', (tester) async {
    final tray = start();
    await expectLater(tray.trackRemoval(id: 'x', name: 'Arena', action: () async => throw 'busy disk'), throwsA('busy disk'));
    await tray.trackRemoval(id: 'x', name: 'Arena', action: () async {});
    expect(only().status, TaskStatus.completed);
    expect(only().errorMessage, isNull);
    await tester.pump(taskErrorRemovalDelay);
  });

  testWidgets('removals are worded as removals, and an ignored error leaves no row', (tester) async {
    final tray = start();
    await tray.trackRemoval(id: 'a', name: 'Godot 4.3', kind: TrayRemoval.remove, action: () async {});
    expect(trayRowsOf(container), ['completed Removed Godot 4.3']);
    await expectLater(
      tray.trackRemoval(id: 'b', name: 'branch x', ignore: (_) => true, action: () async => throw StateError('busy')),
      throwsStateError,
    );
    expect(trayRowsOf(container), ['completed Removed Godot 4.3']);
    await tester.pump(taskCompletedRemovalDelay);
  });

  testWidgets('a second run of the same deletion gets its own row', (tester) async {
    final tray = start();
    final first = Completer<void>();
    final second = Completer<void>();
    final a = tray.trackRemoval(id: 'x', name: 'Godot 4.3', action: () => first.future);
    final b = tray.trackRemoval(id: 'x', name: 'Godot 4.3', action: () => second.future);

    first.complete();
    await a;
    await tester.pump(taskCompletedRemovalDelay);
    expect(trayRowsOf(container), ['running Deleting Godot 4.3']);

    second.completeError('not found');
    await expectLater(b, throwsA('not found'));
    expect(trayRowsOf(container), ["error Couldn't delete Godot 4.3"]);
    await tester.pump(taskErrorRemovalDelay);
  });

  testWidgets('a partly failed batch says how many failed', (tester) async {
    final tray = start();
    await expectLater(
      tray.trackRemoval(id: 'x', name: '5 projects', failedName: () => '1 of 5 projects', action: () async => throw 'editor open'),
      throwsA('editor open'),
    );
    expect(trayRowsOf(container), ["error Couldn't delete 1 of 5 projects"]);
    await tester.pump(taskErrorRemovalDelay);
  });

  testWidgets('a deletion that outlives the tray does not throw', (tester) async {
    final tray = start();
    final gate = Completer<void>();
    final done = tray.trackRemoval(id: 'x', name: 'Arena', action: () => gate.future);
    container.dispose();
    gate.complete();
    await done;
  });
}
