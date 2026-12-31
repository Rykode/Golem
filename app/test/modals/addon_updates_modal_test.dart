import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart' show Opacity;
import 'package:godothub/modals/addon_updates_modal.dart';
import 'package:godothub/src/rust/api/types.dart';
import 'package:godothub/ui/core/i18n.dart';

import '../projects/project_actions_test.dart' show openModal, settle, drainToasts;
import '../support/fake_rust.dart';
import '../ui/i18n_setup.dart';

AddonCheck addon(String folder, String status, {String matchedBy = 'install', String latest = '2.0', String? asset}) => AddonCheck(
  folder: folder,
  name: folder,
  installedVersion: '1.0',
  latestVersion: status == 'unknown' ? '' : latest,
  status: status,
  assetId: status == 'unknown' ? null : asset ?? 'id-$folder',
  title: status == 'unknown' ? '' : folder,
  matchedBy: status == 'unknown' ? '' : matchedBy,
);

void main() {
  late FakeRustApi rust;
  final updated = <String>[];

  setUp(setUpTestI18n);
  setUp(() {
    updated.clear();
    rust = installFakeRust()
      ..on(
        'crateApiAddonsCheckAllAddonUpdates',
        () async => [
          ProjectAddonCheck(
            projectId: 'p1',
            projectName: 'Alpha',
            addons: [
              addon('locked', 'update'),
              addon('mine', 'unknown'),
              addon('guessed', 'update', matchedBy: 'name'),
            ],
          ),
          ProjectAddonCheck(
            projectId: 'p2',
            projectName: 'Beta',
            addons: [addon('dialogic', updated.contains('p2/dialogic') ? 'current' : 'update')],
          ),
          const ProjectAddonCheck(projectId: 'p3', projectName: 'Gone', error: 'The project folder no longer exists', addons: []),
        ],
      )
      ..on('crateApiAddonsUpdateProjectAddon', ({required String id, required String folder, required String assetId}) async {
        updated.add('$id/$folder');
        if (folder == 'locked') throw 'Close this project in Godot before changing its files.';
        return <String>[];
      });
  });

  testWidgets('lists every project, and update all changes exact matches only after confirming', (tester) async {
    await openModal(tester, (close) => AddonUpdatesModal(onClose: close));
    // The rows arrive with a reveal, and must end up visible.
    expect(find.ancestor(of: find.text('dialogic'), matching: find.byWidgetPredicate((w) => w is Opacity && w.opacity < 1)), findsNothing);

    for (final text in ['Alpha', 'Beta', 'Gone', 'The project folder no longer exists']) {
      expect(find.text(text), findsOneWidget);
    }
    expect(find.text(ghTr('addon_updates.status_unknown')), findsOneWidget);
    expect(find.text(ghTr('addon_updates.status_current')), findsNothing);
    expect(find.text(ghTr('project_addons.update')), findsNWidgets(3));

    await tester.tap(find.text(ghTr('addon_updates.update_all')));
    await settle(tester);
    expect(find.text('Alpha · locked: 1.0 → 2.0'), findsOneWidget);
    expect(find.text('Beta · dialogic: 1.0 → 2.0'), findsOneWidget);
    expect(find.textContaining('guessed:'), findsNothing);
    expect(updated, isEmpty);

    await tester.tap(find.text(ghTr('addon_updates.update_all')).last);
    await settle(tester);
    expect(updated, ['p1/locked', 'p2/dialogic']);
    expect(find.text('Close this project in Godot before changing its files.'), findsOneWidget);
    expect(find.text(ghTr('addon_updates.status_current')), findsOneWidget);
    expect(find.text(ghTr('project_addons.update')), findsNWidgets(2));
    expect(rust.callCount('crateApiAddonsCheckAllAddonUpdates'), 2);
    await drainToasts(tester);
  });

  testWidgets('folders from one download are named in the confirm and installed once', (tester) async {
    rust.on(
      'crateApiAddonsCheckAllAddonUpdates',
      () async => [
        ProjectAddonCheck(
          projectId: 'p1',
          projectName: 'Alpha',
          addons: [
            addon('core', 'update', asset: '7'),
            addon('extra', 'update', asset: '7'),
          ],
        ),
      ],
    );
    await openModal(tester, (close) => AddonUpdatesModal(onClose: close));

    await tester.tap(find.text(ghTr('project_addons.update')).first);
    await settle(tester);
    expect(find.textContaining(ghTr('addon_updates.confirm_shared', args: {'folders': 'extra'})), findsOneWidget);
    await tester.tap(find.text(ghTr('project_addons.update')).last);
    await settle(tester);

    await tester.tap(find.text(ghTr('addon_updates.update_all')));
    await settle(tester);
    await tester.tap(find.text(ghTr('addon_updates.update_all')).last);
    await settle(tester);
    expect(updated, ['p1/core', 'p1/core']);
    await drainToasts(tester);
  });

  testWidgets('one addon updates only after its own confirm', (tester) async {
    await openModal(tester, (close) => AddonUpdatesModal(onClose: close));

    await tester.tap(find.text(ghTr('project_addons.update')).at(1));
    await settle(tester);
    expect(updated, isEmpty);

    await tester.tap(find.text(ghTr('project_addons.update')).last);
    await settle(tester);
    expect(updated, ['p1/guessed']);
    await drainToasts(tester);
  });
}
