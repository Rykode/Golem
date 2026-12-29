import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/ping/usage_ping.dart';
import 'package:godothub/settings/categories/advanced_settings.dart';
import 'package:godothub/src/ui_prefs.dart';
import 'package:godothub/ui/controls/toggle.dart';

import '../settings/settings_view_test.dart' show pumpSettings, ts;
import '../support/fake_rust.dart';
import '../ui/i18n_setup.dart';

void main() {
  setUp(setUpTestI18n);
  setUp(installFakeRust);

  testWidgets('the ping is on by default and the switch turns it off and on', (tester) async {
    UiPrefsStore.instance = UiPrefsStore(MemoryUiPrefsBackend());
    await pumpSettings(tester, body: const SingleChildScrollView(child: AdvancedSettings()));
    await tester.pumpAndSettle();
    final toggle = find.byWidgetPredicate((w) => w is GhToggle && w.label == ts('usage_ping_label'));
    expect(tester.widget<GhToggle>(toggle).checked, isTrue);

    await tester.tap(toggle);
    await tester.pumpAndSettle();
    expect(UiPrefsStore.instance.getItem(pingOffKey), '1');
    expect(tester.widget<GhToggle>(toggle).checked, isFalse);

    await tester.tap(toggle);
    await tester.pumpAndSettle();
    expect(UiPrefsStore.instance.getItem(pingOffKey), isNull);
  });
}
