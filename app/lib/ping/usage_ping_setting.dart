import 'package:flutter/widgets.dart';

import '../settings/categories/settings_option_controls.dart';
import '../src/ui_prefs.dart';
import '../ui/controls/toggle.dart';
import 'usage_ping.dart';

/// The off switch for the anonymous daily ping. Kept in UI prefs, so it is per computer.
class UsagePingSetting extends StatefulWidget {
  const UsagePingSetting({super.key});

  @override
  State<UsagePingSetting> createState() => _UsagePingSettingState();
}

class _UsagePingSettingState extends State<UsagePingSetting> {
  @override
  Widget build(BuildContext context) {
    final prefs = UiPrefsStore.instance;
    final title = settingsTr('usage_ping_label');
    return SettingsActionCard(
      title: title,
      action: GhToggle(checked: prefs.getItem(pingOffKey) == null, label: title, onChanged: (on) => setState(() => setPingEnabled(on))),
    );
  }
}
