import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/state/task_tray.dart';

/// The tray rows as `status label`, for tests that drive a real screen.
List<String> trayRows(WidgetTester tester) => trayRowsOf(ProviderScope.containerOf(tester.element(find.byType(Navigator).first), listen: false));

List<String> trayRowsOf(ProviderContainer container) => [
  for (final task in container.read(taskTrayProvider)) '${task.status.name} ${task.label}',
];
