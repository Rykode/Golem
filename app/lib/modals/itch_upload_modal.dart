import 'package:material_ui/material_ui.dart';

import '../api/itch.dart';
import '../api/opener.dart';
import '../console/console_request.dart';
import '../design/design.dart';
import '../motion/presence.dart';
import '../src/rust/api/types.dart';
import '../ui/controls/text_input.dart';
import '../ui/core/i18n.dart';
import '../ui/feedback/modal_shell.dart';
import '../ui/feedback/toast.dart';
import '../ui/reusables/modal_kit.dart';

String _t(String key, {Map<String, Object?> args = const {}}) => ghTr('build_export.$key', args: args);

// The same rules the core applies before anything reaches butler.
const _slug = r'[A-Za-z0-9_][A-Za-z0-9_.-]{0,99}';
final _targetPattern = RegExp('^$_slug/$_slug\$');
final _channelPattern = RegExp('^$_slug\$');

/// The confirm step before an export is pushed to itch.io. Nothing is sent until the Upload button.
class ItchUploadModal extends StatefulWidget {
  const ItchUploadModal({super.key, required this.run, required this.onStarted, required this.onClose});

  final ExportRun run;
  final VoidCallback onStarted;
  final VoidCallback onClose;

  @override
  State<ItchUploadModal> createState() => _ItchUploadModalState();
}

class _ItchUploadModalState extends State<ItchUploadModal> {
  final _target = TextEditingController();
  final _channel = TextEditingController();
  ItchPreview? _preview;
  String? _error;
  bool _busy = false;

  @override
  void initState() {
    super.initState();
    _target.addListener(() => setState(() {}));
    _channel.addListener(() => setState(() {}));
    ItchApi.preview(widget.run.id).then(
      (preview) {
        if (!mounted) return;
        final remembered = ItchApi.remembered(widget.run.projectId);
        _target.text = remembered.target;
        _channel.text = remembered.channels[widget.run.presetName] ?? preview.suggestedChannel;
        setState(() => _preview = preview);
      },
      onError: (Object reason) {
        if (mounted) setState(() => _error = '$reason');
      },
    );
  }

  @override
  void dispose() {
    _target.dispose();
    _channel.dispose();
    super.dispose();
  }

  String get _destination => '${_target.text.trim()}:${_channel.text.trim()}';

  bool get _ready =>
      !_busy && _preview?.butler != null && _targetPattern.hasMatch(_target.text.trim()) && _channelPattern.hasMatch(_channel.text.trim());

  Future<void> _upload() async {
    final preview = _preview;
    if (preview == null || !_ready) return;
    final target = _target.text.trim();
    final channel = _channel.text.trim();
    setState(() {
      _busy = true;
      _error = null;
    });
    try {
      final id = await ItchApi.push(widget.run.id, target, channel, preview.version);
      ItchApi.remember(widget.run.projectId, widget.run.presetName, target, channel);
      requestOpenConsole(id, name: '${widget.run.projectName} · ${_t('itch_console')}');
      if (!mounted) return;
      widget.onClose();
      widget.onStarted();
    } catch (reason) {
      if (mounted) {
        setState(() {
          _error = '$reason';
          _busy = false;
        });
      }
    }
  }

  Widget _field(GhTheme theme, TextEditingController controller, String label, {String? hint, required String keyName}) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    spacing: theme.space(2),
    children: [
      GhFieldLabel(label),
      GhTextInput(
        key: ValueKey(keyName),
        controller: controller,
        placeholder: hint ?? label,
        semanticLabel: label,
        mono: true,
      ),
    ],
  );

  Widget _details(GhTheme theme, ItchPreview preview) {
    final small = theme.text(size: GhTextSize.xs, color: theme.muted, lineHeight: 1.625);
    final version = preview.version;
    final outputName = widget.run.outputPath.split(RegExp(r'[\\/]')).last;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      spacing: theme.space(4),
      children: [
        if (preview.butler == null)
          GhAlertBox(
            tone: GhAlertTone.amber,
            strong: true,
            padding: 4,
            text: _t('itch_missing_butler'),
            child: Align(
              alignment: AlignmentDirectional.centerStart,
              child: Padding(
                padding: EdgeInsets.only(top: theme.space(3)),
                child: GhOutlineAction(
                  onPressed: () => OpenerApi.openUrl(butlerDocsUrl).catchError((Object e) => ghToasts.reportError(e)),
                  icon: GhIcons.externalLink,
                  label: _t('itch_get_butler'),
                ),
              ),
            ),
          ),
        _field(theme, _target, _t('itch_target'), hint: _t('itch_target_hint'), keyName: 'itch-target'),
        _field(theme, _channel, _t('itch_channel'), keyName: 'itch-channel'),
        Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          spacing: theme.space(1),
          children: [
            GhFieldLabel(_t(preview.isFolder ? 'itch_source_folder' : 'itch_source_file')),
            Text(
              preview.path,
              style: theme.text(size: GhTextSize.xs, mono: true, color: theme.ink),
            ),
            if (preview.isFolder) Text(_t('itch_folder_items', args: {'count': preview.items}), style: small),
            Text(version == null ? _t('itch_no_version') : _t('itch_version', args: {'version': version}), style: small),
          ],
        ),
        if (preview.suggestedChannel == 'html5' && preview.isFolder && outputName.toLowerCase() != 'index.html')
          GhAlertBox(tone: GhAlertTone.amber, text: _t('itch_index')),
        if (preview.butler != null && !preview.signedIn) Text(_t('itch_sign_in'), style: small),
        if (_ready)
          Text(
            _t('itch_summary', args: {'target': _destination}),
            style: theme.text(size: GhTextSize.sm, weight: GhWeight.medium, color: theme.ink),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    final preview = _preview;
    return GhModalShell(
      icon: GhIcon(GhIcons.cloudArrowDown, size: theme.space(5), color: theme.accentBright),
      title: _t('itch_upload'),
      maxWidth: GhModalWidth.lg,
      onClose: _busy ? null : widget.onClose,
      error: _error,
      footer: ghModalActions(
        trailing: [GhOutlineAction(onPressed: _busy ? null : widget.onClose, label: ghTr('cancel'))],
        primary: GhOutlineAction(onPressed: _ready ? _upload : null, primary: true, busy: _busy, label: _t('itch_confirm')),
      ),
      child: Padding(
        padding: EdgeInsets.fromLTRB(theme.space(6), 0, theme.space(6), theme.space(6)),
        child: preview == null
            ? (_error != null
                  ? const SizedBox.shrink()
                  : Row(
                      spacing: theme.space(2),
                      children: [
                        GhSpinnerIcon(size: 4, color: theme.muted),
                        Text(
                          _t('itch_checking'),
                          style: theme.text(size: GhTextSize.sm, color: theme.muted),
                        ),
                      ],
                    ))
            : GhPresence(visible: true, kind: GhPresenceKind.popover, child: _details(theme, preview)),
      ),
    );
  }
}
