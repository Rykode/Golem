import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../design/design.dart';
import '../state/section_search.dart';
import '../ui/core/interaction.dart';
import '../ui/feedback/toast.dart';

export '../ui/reusables/segmented.dart';

/// Readable text for an error shown inline in a status row (toasts go through
/// `ghToasts.reportError`, which strips the same prefix).
String settingsErrorText(Object? error) {
  const prefix = 'Exception: ';
  final text = '$error';
  return text.startsWith(prefix) ? text.substring(prefix.length) : text;
}

extension SettingsSaveReport on Future<Object?> {
  /// For a save nothing awaits: a failed write is shown instead of dropped.
  void orToast() => then<void>((_) {}, onError: ghToasts.reportError);
}

class SettingsSubsection extends ConsumerStatefulWidget {
  const SettingsSubsection({
    super.key,
    required this.id,
    this.title,
    this.titleWidget,
    this.inline = false,
    this.fill = false,
    this.bare = false,
    this.searchText,
    required this.child,
  });

  final String id;
  final String? title;
  final Widget? titleWidget;
  final bool inline;
  final bool fill;

  /// The child draws its own card; the section only takes part in the search.
  final bool bare;
  final String? searchText;
  final Widget child;

  @override
  ConsumerState<SettingsSubsection> createState() => _SettingsSubsectionState();
}

class _SettingsSubsectionState extends ConsumerState<SettingsSubsection> {
  bool? _reported;
  late final SectionSearchNotifier _search = ref.read(sectionSearchProvider.notifier);

  void _report(bool matched) {
    if (_reported == matched) return;
    _reported = matched;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      if (mounted && _reported == matched) _search.reportMatch(widget.id, matched);
    });
  }

  /// After the frame: a provider cannot change while the tree is being built.
  void _forget(String id) {
    final search = _search;
    SchedulerBinding.instance.addPostFrameCallback((_) {
      try {
        search.forget(id);
      } catch (_) {}
    });
  }

  @override
  void didUpdateWidget(SettingsSubsection old) {
    super.didUpdateWidget(old);
    // an id made from a translated title changes with the language
    if (old.id == widget.id) return;
    if (_reported ?? false) _forget(old.id);
    _reported = null;
  }

  @override
  void dispose() {
    if (_reported ?? false) _forget(widget.id);
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final query = ref.watch(sectionSearchProvider.select((s) => s.query));
    final matches = matchesSearch(query, [widget.title, widget.searchText]);
    _report(matches);
    if (!matches) return const SizedBox.shrink();
    if (widget.bare) return widget.child;
    final theme = GhTheme.of(context);
    final titleText = widget.title;
    final Widget? heading =
        widget.titleWidget ??
        (titleText == null || titleText.isEmpty
            ? null
            : Text(
                titleText,
                style: theme.text(size: GhTextSize.sm, weight: GhWeight.medium, color: theme.ink),
              ));
    final child = titleText == null || titleText.isEmpty ? widget.child : GhFieldName(name: titleText, child: widget.child);
    final Widget body;
    if (!widget.inline) {
      body = Column(crossAxisAlignment: CrossAxisAlignment.stretch, spacing: theme.space(2), children: [?heading, child]);
    } else if (widget.fill) {
      body = Row(
        spacing: theme.space(4),
        children: [
          ?heading,
          Expanded(child: child),
        ],
      );
    } else {
      body = Row(
        spacing: theme.space(4),
        children: [
          ?heading,
          Expanded(child: SettingsDividerLine(theme: theme)),
          child,
        ],
      );
    }
    return Container(
      padding: EdgeInsets.all(theme.space(4)),
      decoration: BoxDecoration(color: theme.overlay, borderRadius: BorderRadius.circular(theme.radiusItem)),
      child: body,
    );
  }
}

class SettingRow extends StatelessWidget {
  const SettingRow({super.key, required this.label, required this.child, this.divider = false});

  final String label;
  final Widget child;
  final bool divider;

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    // The label is capped so a long label or a large text scale wraps instead
    // of pushing the fixed-width control out of the row.
    final row = LayoutBuilder(
      builder: (context, constraints) => Row(
        spacing: theme.space(4),
        children: [
          ConstrainedBox(
            constraints: BoxConstraints(maxWidth: constraints.maxWidth.isFinite ? constraints.maxWidth * 0.6 : double.infinity),
            child: Text(
              label,
              overflow: TextOverflow.ellipsis,
              maxLines: 2,
              style: theme.text(size: GhTextSize.xs, weight: GhWeight.medium, color: theme.muted),
            ),
          ),
          Expanded(child: SettingsDividerLine(theme: theme)),
          child,
        ],
      ),
    );
    if (!divider) return row;
    return Container(
      padding: EdgeInsets.only(top: theme.space(4)),
      decoration: BoxDecoration(
        border: Border(top: BorderSide(color: theme.line)),
      ),
      child: row,
    );
  }
}

class SettingsDividerLine extends StatelessWidget {
  const SettingsDividerLine({super.key, required this.theme});

  final GhTheme theme;

  @override
  Widget build(BuildContext context) {
    return ExcludeSemantics(child: Container(height: 1, color: theme.line));
  }
}
