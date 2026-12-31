import 'package:material_ui/material_ui.dart';

import '../api/asset_library.dart';
import '../assets/asset_common.dart';
import '../design/design.dart';
import '../logic/friendly_error.dart';
import '../motion/motion.dart';
import '../motion/reveal.dart';
import '../src/rust/api/types.dart';
import '../ui/core/button.dart';
import '../ui/core/i18n.dart';
import '../ui/feedback/confirm_dialog.dart';
import '../ui/feedback/modal_shell.dart';
import '../ui/feedback/toast.dart';
import '../ui/reusables/card_kit.dart';
import '../ui/reusables/modal_kit.dart';
import '../ui/reusables/state_panel.dart';
import '../ui/shell/disclosure.dart';
import '../ui/shell/smooth_scroll.dart';

String _t(String key, {num? count, Map<String, Object?> args = const {}}) => ghTr('addon_updates.$key', count: count, args: args);

String _one(String key, {Map<String, Object?> args = const {}}) => ghTr('project_addons.$key', args: args);

/// One addon folder of one project.
typedef _Target = ({ProjectAddonCheck project, AddonCheck addon});

String _key(_Target target) => '${target.project.projectId}/${target.addon.folder}';

String _version(String version) => version.isEmpty ? _t('version_unknown') : version;

/// Addon updates for every project in one place. Nothing changes until an update button is pressed.
class AddonUpdatesModal extends StatefulWidget {
  const AddonUpdatesModal({super.key, required this.onClose});

  final VoidCallback onClose;

  @override
  State<AddonUpdatesModal> createState() => _AddonUpdatesModalState();
}

class _AddonUpdatesModalState extends State<AddonUpdatesModal> {
  List<ProjectAddonCheck>? _checks;
  bool _checking = true;
  bool _busy = false;
  String? _updating;
  String _error = '';
  final Map<String, String> _failures = {};

  @override
  void initState() {
    super.initState();
    _check();
  }

  Future<void> _check({bool keepFailures = false}) async {
    setState(() {
      _checking = true;
      _error = '';
      if (!keepFailures) _failures.clear();
    });
    try {
      final result = await AssetLibraryApi.allAddonUpdates();
      if (mounted) setState(() => _checks = result);
    } catch (reason) {
      if (mounted) setState(() => _error = friendlyError(reason));
    } finally {
      if (mounted) setState(() => _checking = false);
    }
  }

  List<_Target> get _targets => [
    for (final project in _checks ?? const <ProjectAddonCheck>[])
      for (final addon in project.addons) (project: project, addon: addon),
  ];

  /// Installing an asset writes every folder it ships, so these change together.
  List<_Target> _sharing(_Target target) => [
    for (final other in _targets)
      if (other.project.projectId == target.project.projectId &&
          other.addon.matchedBy == 'install' &&
          other.addon.assetId == target.addon.assetId)
        other,
  ];

  Future<void> _confirmOne(_Target target) async {
    final addon = target.addon;
    final others = [
      for (final other in _sharing(target))
        if (other.addon.folder != addon.folder) other.addon.folder,
    ];
    final ok = await showGhConfirmDialog(
      context,
      title: _one('confirm_title', args: {'name': addon.title}),
      description: [
        '${target.project.projectName}: ${_one('confirm_description', args: {'folder': addon.folder, 'version': _version(addon.latestVersion)})}',
        if (others.isNotEmpty) _t('confirm_shared', args: {'folders': others.join(', ')}),
      ].join(' '),
      confirmLabel: _one('update'),
    );
    if (ok && mounted) await _run([target]);
  }

  Future<void> _confirmAll(List<_Target> targets, int byName) async {
    final theme = GhTheme.of(context);
    final ok = await showGhConfirmDialog(
      context,
      title: _t('confirm_all_title', count: targets.length),
      descriptionContent: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        spacing: theme.space(3),
        children: [
          Text(_t('confirm_all_description')),
          ConstrainedBox(
            constraints: BoxConstraints(maxHeight: theme.space(60)),
            child: SingleChildScrollView(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                spacing: theme.space(1.5),
                children: [
                  for (final (:project, :addon) in targets)
                    Text(
                      '${project.projectName} · ${addon.name}: ${_version(addon.installedVersion)} → ${_version(addon.latestVersion)}',
                      style: theme.text(size: GhTextSize.xs, color: theme.ink),
                    ),
                ],
              ),
            ),
          ),
          if (byName > 0) Text(_t('confirm_all_skipped', count: byName)),
        ],
      ),
      confirmLabel: _t('update_all'),
    );
    if (ok && mounted) await _run(targets);
  }

  /// Updates one addon at a time; a failure is shown on its row and the rest still run.
  Future<void> _run(List<_Target> targets) async {
    setState(() => _busy = true);
    var done = 0;
    final installed = <(String, String)>{};
    for (final target in targets) {
      if (!mounted) return;
      final key = _key(target);
      // One install covers every folder of the asset.
      if (!installed.add((target.project.projectId, target.addon.assetId!))) continue;
      setState(() {
        _updating = key;
        _failures.remove(key);
      });
      try {
        final kept = await AssetLibraryApi.updateAddon(target.project.projectId, target.addon.folder, target.addon.assetId!);
        toastKeptFiles(target.project.projectName, kept);
        done += targets.where((t) => t.project.projectId == target.project.projectId && t.addon.assetId == target.addon.assetId).length;
      } catch (reason) {
        if (mounted) setState(() => _failures[key] = friendlyError(reason));
      }
    }
    if (done > 0) {
      ghToasts.pushToast(
        GhToastType.success,
        done == 1 && targets.length == 1 ? _one('updated', args: {'name': targets.first.addon.title}) : _t('updated_count', count: done),
      );
    }
    if (!mounted) return;
    setState(() {
      _busy = false;
      _updating = null;
    });
    // Asked again rather than assumed: a new release can drop a folder, which then stays as it was.
    if (done > 0) await _check(keepFailures: true);
  }

  Widget _row(GhTheme theme, _Target target) {
    final addon = target.addon;
    final key = _key(target);
    final failure = _failures[key];
    final (tone, label) = switch (addon.status) {
      'update' => (GhTone.amber, _t('status_update')),
      'current' => (GhTone.mint, _t('status_current')),
      'failed' => (GhTone.danger, _t('status_failed')),
      'uncomparable' => (GhTone.muted, _t('status_uncomparable')),
      _ => (GhTone.muted, _t('status_unknown')),
    };
    return Container(
      padding: EdgeInsets.symmetric(horizontal: theme.space(4), vertical: theme.space(3)),
      decoration: BoxDecoration(
        color: theme.overlay,
        borderRadius: BorderRadius.circular(theme.radiusItem),
        border: Border.all(color: theme.line),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            spacing: theme.space(3),
            children: [
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  spacing: theme.space(1),
                  children: [
                    Wrap(
                      crossAxisAlignment: WrapCrossAlignment.center,
                      spacing: theme.space(2),
                      runSpacing: theme.space(1),
                      children: [
                        Text(
                          addon.name,
                          style: theme.text(size: GhTextSize.sm, weight: GhWeight.medium, color: theme.ink),
                        ),
                        AnimatedSwitcher(
                          duration: GhMotion.of(context).css(GhDurations.interactive),
                          child: GhBadge(key: ValueKey(label), label: label, tone: tone),
                        ),
                      ],
                    ),
                    Text(
                      '${_t('installed', args: {'version': _version(addon.installedVersion)})} · '
                      '${_t('available', args: {'version': _version(addon.latestVersion)})}',
                      style: theme.text(size: GhTextSize.x2s, mono: true, color: theme.muted),
                    ),
                    if (addon.matchedBy == 'name' && addon.title.isNotEmpty)
                      Text(
                        _one('matched_by_name', args: {'title': addon.title}),
                        style: theme.text(size: GhTextSize.xs, color: theme.muted),
                      ),
                  ],
                ),
              ),
              if (addon.status == 'update')
                GhOutlineAction(
                  onPressed: _busy || _checking ? null : () => _confirmOne(target),
                  icon: GhIcons.cloudArrowDown,
                  busy: _updating == key,
                  label: _updating == key ? _one('updating') : _one('update'),
                  semanticLabel: '${_one('update')} ${addon.name}, ${target.project.projectName}',
                ),
            ],
          ),
          GhDisclosure(
            open: failure != null,
            child: Padding(
              padding: EdgeInsets.only(top: theme.space(2)),
              child: Text(
                failure ?? '',
                style: theme.text(size: GhTextSize.xs, color: theme.dangerText),
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _results(GhTheme theme) {
    final checks = _checks;
    if (checks == null) {
      return _checking
          ? GhStatePanel.loading(title: _t('checking'))
          : GhStatePanel.error(title: _t('error_title'), message: _error, onRetry: _check);
    }
    if (checks.isEmpty) return GhStatePanel.empty(title: _t('empty'), icon: GhIcons.plug);
    final targets = _targets;
    final available = targets.where((t) => t.addon.status == 'update').length;
    final unchecked = targets.where((t) => t.addon.status != 'update' && t.addon.status != 'current').length;
    final unreadable = checks.where((c) => c.error != null).length;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: theme.space(3),
      children: [
        Row(
          spacing: theme.space(3),
          children: [
            Expanded(
              child: Text(
                [
                  if (available > 0) ghTr('project_addons.updates_available', count: available),
                  if (unchecked > 0) _t('unchecked', count: unchecked),
                  if (unreadable > 0) _t('unreadable', count: unreadable),
                  if (available == 0 && unchecked == 0 && unreadable == 0) _one('all_current'),
                ].join(' · '),
                style: theme.text(size: GhTextSize.sm, weight: GhWeight.medium, color: theme.ink),
              ),
            ),
            GhOutlineAction(
              onPressed: _checking || _busy ? null : _check,
              icon: GhIcons.refresh,
              spinIcon: _checking,
              label: _checking ? _one('checking') : _t('check_again'),
            ),
          ],
        ),
        if (_error.isNotEmpty) GhAlertBox(tone: GhAlertTone.danger, text: _error, strong: true),
        for (final project in checks) ...[
          Padding(
            padding: EdgeInsets.only(top: theme.space(2)),
            child: Text(
              project.projectName,
              style: theme.text(size: GhTextSize.sm, weight: GhWeight.semibold, color: theme.muted),
            ),
          ),
          if (project.error != null) GhAlertBox(tone: GhAlertTone.danger, text: project.error!),
          for (final addon in project.addons)
            GhReveal(
              key: ValueKey('${project.projectId}/${addon.folder}'),
              id: 'addon-updates:${project.projectId}/${addon.folder}',
              child: _row(theme, (project: project, addon: addon)),
            ),
        ],
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    final updates = _targets.where((t) => t.addon.status == 'update').toList();
    // A match by name is a guess, so those are only updated one at a time.
    final exact = updates.where((t) => t.addon.matchedBy == 'install').toList();
    return GhModalShell(
      icon: GhIcon(GhIcons.plug, size: theme.space(5), color: theme.accentBright),
      title: _t('title'),
      maxWidth: GhModalWidth.x2l,
      bodyHeight: GhModalShell.tallBodyHeight(context),
      onClose: _busy ? null : widget.onClose,
      footer: ghModalActions(
        trailing: [GhButton(onPressed: _busy ? null : widget.onClose, label: context.tr.common.close, variant: GhButtonVariant.ghost)],
        primary: GhButton(
          onPressed: _busy || _checking || exact.isEmpty ? null : () => _confirmAll(exact, updates.length - exact.length),
          label: _t('update_all'),
          variant: GhButtonVariant.primary,
        ),
      ),
      child: GhRevealScope(
        child: GhScrollView(padding: EdgeInsets.all(theme.space(6)), child: _results(theme)),
      ),
    );
  }
}
