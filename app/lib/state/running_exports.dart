import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/events.dart';
import 'api_data.dart';

/// The ids of the exports that have started and not finished. Exports have no task tray entry.
final runningExportsProvider = NotifierProvider<RunningExportsNotifier, Set<String>>(RunningExportsNotifier.new);

class RunningExportsNotifier extends Notifier<Set<String>> {
  @override
  Set<String> build() {
    ref.listenAppEvents({AppEventKind.exportStarted, AppEventKind.exportFinished}, (event) {
      final run = event.exportRun;
      if (run == null) return;
      state = event.kind == AppEventKind.exportStarted
          ? {...state, run.id}
          : {
              for (final id in state)
                if (id != run.id) id,
            };
    });
    return const {};
  }
}
