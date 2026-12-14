import 'dart:convert';
import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:godothub/dashboard/dashboard_logic.dart';
import 'package:godothub/i18n/i18n.dart';
import 'package:godothub/logic/last_opened.dart';
import 'package:godothub/ui/overlays/date_picker.dart';
import 'package:intl/date_symbol_data_local.dart';

void main() {
  final fixture = jsonDecode(File('test/fixtures/intl_dates.json').readAsStringSync()) as Map<String, dynamic>;
  final dates = [DateTime(2026, 1, 5), DateTime(2026, 11, 20), DateTime(2031, 12, 31)];
  final times = [DateTime(2026, 1, 5, 0, 7), DateTime(2026, 1, 5, 12), DateTime(2026, 1, 5, 14, 30)];
  final locales = fixture['locales'] as Map<String, dynamic>;

  setUpAll(initializeDateFormatting);

  test('Intl fixtures cover every app locale', () {
    expect(locales.keys, unorderedEquals(AppLocale.values.map((locale) => locale.languageTag)));
  });

  for (final entry in locales.entries) {
    test('${entry.key} date parts match Chromium Intl (CLDR ${fixture['cldr']})', () {
      final expected = entry.value as Map<String, dynamic>;
      expect([for (final d in dates) ghFormatDate(d, entry.key)], expected['dates']);
      expect(ghMonthNames(entry.key), expected['months']);
      expect(ghWeekdayNames(entry.key), expected['weekdays']);
    });

    test('${entry.key} 12-hour clock and daily chart match Intl', () {
      final previous = LocaleSettings.currentLocale;
      addTearDown(() => LocaleSettings.setLocaleSync(previous));
      LocaleSettings.setLocaleSync(ghAppLocaleFor(entry.key)!);
      final expected = entry.value as Map<String, dynamic>;
      final clock = [for (final time in times) formatTime(time, LastOpenedTimeFormat.h12)];
      expect(clock, expected['times12h']);
      expect(t.settings.k12h, contains('{{time}}'));
      expect([
        for (final time in times) activityLabel(ActivityRange.daily, time.toIso8601String(), LastOpenedTimeFormat.h12),
      ], expected['hours12h']);
      expect(formatTime(times.last, LastOpenedTimeFormat.h24), '14:30');
    }, skip: entry.key == 'ja-JP' ? 'Japanese still uses the untranslated clock patterns.' : false);
  }
}
