import 'package:material_ui/material_ui.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../api/itch.dart';
import '../../api/opener.dart';
import '../../design/design.dart';
import '../../logic/settings_copy.dart';
import '../../state/settings.dart';
import '../../ui/controls/toggle.dart';
import '../../ui/core/i18n.dart';
import '../../ui/feedback/toast.dart';
import '../settings_parts.dart';
import 'settings_buttons.dart';

String _ts(String key, {Map<String, Object?> args = const {}}) => ghTr('settings:$key', args: args);

class ItchSetting extends ConsumerStatefulWidget {
  const ItchSetting({super.key});

  @override
  ConsumerState<ItchSetting> createState() => _ItchSettingState();
}

class _ItchSettingState extends ConsumerState<ItchSetting> {
  String? _butler;
  bool _checking = true;
  int _sequence = 0;

  @override
  void initState() {
    super.initState();
    _refresh(ref.read(settingsProvider).value?.butlerPath);
  }

  void _refresh(String? chosen) {
    final request = ++_sequence;
    setState(() => _checking = true);
    void done(String? butler) {
      if (!mounted || request != _sequence) return;
      setState(() {
        _butler = butler;
        _checking = false;
      });
    }

    ItchApi.findButler(chosen).then(done, onError: (Object _) => done(null));
  }

  void _setPath(String? path) {
    final settings = ref.read(settingsProvider).value;
    if (settings == null) return;
    ref.read(settingsProvider.notifier).save(copySettings(settings, butlerPath: () => path)).orToast();
    _refresh(path);
  }

  Future<void> _choose() async {
    final picked = await ItchApi.pickButler();
    if (picked != null && mounted) _setPath(picked);
  }

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    final settings = ref.watch(settingsProvider).value;
    if (settings == null) return const SizedBox.shrink();
    final butler = _butler;
    final help = theme.text(size: GhTextSize.x2s, color: theme.muted, lineHeight: 1.625);
    final found = !_checking && butler != null;
    final message = _checking
        ? _ts('itch_checking')
        : butler != null
        ? _ts('itch_found', args: {'path': butler})
        : _ts(settings.butlerPath == null ? 'itch_not_found' : 'itch_chosen_missing');
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: theme.space(2.5),
      children: [
        GhToggle(
          checked: settings.itchEnabled,
          label: _ts('itch_label'),
          // Turning it off always works; turning it on needs butler.
          onChanged: found || settings.itchEnabled
              ? (checked) => ref.read(settingsProvider.notifier).save(copySettings(settings, itchEnabled: checked)).orToast()
              : null,
        ),
        Text(_ts('itch_desc'), style: help),
        Text(
          message,
          style: theme.text(size: GhTextSize.x2s, weight: GhWeight.medium, color: found ? theme.mint : theme.muted),
        ),
        Wrap(
          spacing: theme.space(2),
          runSpacing: theme.space(2),
          children: [
            if (!_checking && butler == null)
              SettingsButton(
                onPressed: () => OpenerApi.openUrl(butlerDocsUrl).catchError((Object e) => ghToasts.reportError(e)),
                icon: GhIcons.externalLink,
                label: _ts('itch_get'),
                tone: SettingsButtonTone.accent,
                compact: true,
              ),
            SettingsButton(onPressed: _choose, icon: GhIcons.folder, label: _ts('itch_choose'), compact: true),
            if (settings.butlerPath != null)
              SettingsButton(onPressed: () => _setPath(null), label: _ts('itch_auto'), tone: SettingsButtonTone.quiet, compact: true),
            SettingsButton(
              onPressed: _checking ? null : () => _refresh(settings.butlerPath),
              icon: GhIcons.refresh,
              label: _ts('itch_check_again'),
              tone: SettingsButtonTone.quiet,
              compact: true,
            ),
          ],
        ),
      ],
    );
  }
}
