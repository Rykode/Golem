import 'package:material_ui/material_ui.dart';

import '../ui/core/i18n.dart';
import '../ui/feedback/confirm_dialog.dart';

/// Stopping kills the editor outright, so every Stop button asks here first.
Future<bool> confirmStopProject(BuildContext context, String name) {
  final tr = context.tr.common;
  return showGhConfirmDialog(
    context,
    title: tr.stop_project_title.args({'name': name}),
    description: tr.stop_project_desc,
    confirmLabel: tr.stop_project_confirm,
    variant: GhConfirmVariant.danger,
  );
}
