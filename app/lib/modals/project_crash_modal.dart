import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../design/design.dart';
import '../ui/core/button.dart';
import '../ui/core/i18n.dart';
import '../ui/feedback/modal_shell.dart';
import '../ui/feedback/toast.dart';

/// Shown when a project or editor launched from GOLEM exits abnormally.
class ProjectCrashModal extends StatefulWidget {
  const ProjectCrashModal({
    super.key,
    required this.name,
    required this.code,
    required this.onClose,
    required this.onAddTodo,
    this.log = '',
    this.onOpenConsole,
  });

  final String name;
  final String code;

  /// Already redacted. Empty when the run did not write to the in-app console.
  final String log;
  final VoidCallback onClose;
  final Future<void> Function() onAddTodo;
  final VoidCallback? onOpenConsole;

  @override
  State<ProjectCrashModal> createState() => _ProjectCrashModalState();
}

class _ProjectCrashModalState extends State<ProjectCrashModal> {
  bool _adding = false;

  Future<void> _copy() async {
    final summary = ghTr('project_crash_desc', args: {'name': widget.name, 'code': widget.code});
    try {
      await Clipboard.setData(ClipboardData(text: '$summary\n\n${widget.log}'));
      ghToasts.pushToast(GhToastType.success, ghTr('project_crash_copied'));
    } catch (e) {
      ghToasts.reportError(e);
    }
  }

  Future<void> _addTodo() async {
    setState(() => _adding = true);
    try {
      await widget.onAddTodo();
      ghToasts.pushToast(GhToastType.success, ghTr('project_crash_todo_added'));
    } catch (e) {
      ghToasts.reportError(e);
      if (mounted) setState(() => _adding = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    final openConsole = widget.onOpenConsole;
    final addTodo = GhButton(
      onPressed: _adding ? null : () => unawaited(_addTodo()),
      label: ghTr('project_crash_add_todo'),
      variant: openConsole == null ? GhButtonVariant.primary : GhButtonVariant.ghost,
    );
    return GhModalShell(
      icon: GhIcon(GhIcons.alertTriangle, size: theme.space(5), color: theme.danger),
      title: ghTr('project_crash_title'),
      maxWidth: GhModalWidth.lg,
      onClose: widget.onClose,
      footer: ghModalActions(
        trailing: [
          GhButton(onPressed: widget.onClose, label: ghTr('dismiss'), variant: GhButtonVariant.ghost),
          if (widget.log.isNotEmpty)
            GhButton(onPressed: () => unawaited(_copy()), label: ghTr('project_crash_copy_log'), variant: GhButtonVariant.ghost),
          if (openConsole != null) addTodo,
        ],
        primary: openConsole == null
            ? addTodo
            : GhButton(onPressed: openConsole, label: ghTr('project_crash_open_console'), variant: GhButtonVariant.primary),
      ),
      child: Padding(
        padding: EdgeInsets.fromLTRB(theme.space(6), 0, theme.space(6), theme.space(4)),
        child: Align(
          alignment: AlignmentDirectional.centerStart,
          child: Text(
            ghTr('project_crash_desc', args: {'name': widget.name, 'code': widget.code}),
            style: theme.text(size: GhTextSize.sm, color: theme.muted, lineHeight: 1.625),
          ),
        ),
      ),
    );
  }
}
