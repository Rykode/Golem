import 'dart:async';
import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';
import 'package:puff/puff.dart';

import '../../design/design.dart';
import '../../motion/motion.dart';
import '../../motion/presence.dart';
import '../core/ui_settings.dart';
import 'modal_events.dart';
import 'modal_header.dart';
import '../shell/smooth_scroll.dart';

enum GhModalWidth {
  sm(24),
  md(28),
  lg(32),
  xl(36),
  x2l(42),
  x3l(48),
  x4l(56),
  x5l(64),
  x6l(72);

  const GhModalWidth(this.rem);

  final double rem;
}

class GhModalReturnFocus extends InheritedWidget {
  const GhModalReturnFocus({super.key, required this.node, required super.child});

  final FocusNode? node;

  static FocusNode? maybeOf(BuildContext context) => context.getInheritedWidgetOfExactType<GhModalReturnFocus>()?.node;

  @override
  bool updateShouldNotify(GhModalReturnFocus oldWidget) => node != oldWidget.node;
}

class GhModalShell extends StatefulWidget {
  const GhModalShell({
    super.key,
    required this.icon,
    required this.title,
    required this.child,
    this.maxWidth = GhModalWidth.x2l,
    this.onClose,
    this.showClose = true,
    this.onKeyEvent,
    this.footer,
    this.rawFooter,
    this.error,
    this.bodyHeight,
    this.panelHeight,
    this.titleMaxLines = 2,
    this.initialFocus,
    this.isMenuOpen,
    this.staticPreview = false,
    this.dismissOnBackdrop = true,
  });

  final Widget icon;
  final String title;
  final Widget child;
  final GhModalWidth maxWidth;
  final VoidCallback? onClose;
  final bool showClose;
  final FocusOnKeyEventCallback? onKeyEvent;
  final List<Widget>? footer;
  final Widget? rawFooter;
  final String? error;
  final double? bodyHeight;
  final double? panelHeight;
  final int? titleMaxLines;
  final FocusNode? initialFocus;
  final bool Function()? isMenuOpen;
  final bool staticPreview;

  /// Whether clicking the dimmed area outside the panel closes the modal. Escape and the close button still do.
  final bool dismissOnBackdrop;

  static double tallBodyHeight(BuildContext context) => math.min(MediaQuery.sizeOf(context).height * 0.6, GhTheme.of(context).rem(34));

  @override
  State<GhModalShell> createState() => _GhModalShellState();
}

class _GhModalShellState extends State<GhModalShell> {
  final FocusScopeNode _scope = FocusScopeNode(debugLabel: 'GhModalShell');
  late final GhModalFocusHandle _handle = GhModalFocusHandle(_scope);
  FocusNode? _returnFocus;
  ModalRoute<Object?>? _route;
  bool _initialized = false;
  bool _released = false;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _route = ModalRoute.of(context);
    if (_initialized) {
      return;
    }
    _initialized = true;
    if (widget.staticPreview) {
      return;
    }
    _returnFocus = GhModalReturnFocus.maybeOf(context) ?? FocusManager.instance.primaryFocus;
    scheduleMicrotask(() => GhModalEvents.openDialogs.value += 1);
    WidgetsBinding.instance.addPostFrameCallback((_) => scheduleMicrotask(_applyInitialFocus));
    _route?.popped.then((_) => _release());
  }

  void _release() {
    if (_released || widget.staticPreview) {
      return;
    }
    _released = true;
    scheduleMicrotask(() {
      final value = GhModalEvents.openDialogs.value;
      GhModalEvents.openDialogs.value = value > 0 ? value - 1 : 0;
    });
    final target = _returnFocus;
    if (target != null) {
      scheduleMicrotask(() {
        if (target.context?.mounted == true && target.canRequestFocus) {
          target.requestFocus();
        }
      });
    }
  }

  void _applyInitialFocus() {
    if (!mounted) {
      return;
    }
    final preferred = widget.initialFocus;
    if (preferred != null && preferred.context != null && preferred.canRequestFocus) {
      preferred.requestFocus();
      return;
    }
    if (_scope.hasFocus) {
      return;
    }
    (_handle.banner ?? _scope).requestFocus();
  }

  @override
  void dispose() {
    _release();
    _scope.dispose();
    super.dispose();
  }

  bool get _menuOpen => widget.isMenuOpen?.call() ?? GhModalEvents.isMenuOpen;

  void _close() {
    final onClose = widget.onClose;
    if (onClose == null) {
      return;
    }
    final route = _route;
    if (route != null && !route.isCurrent) {
      return;
    }
    onClose();
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    final custom = widget.onKeyEvent?.call(node, event);
    if (custom != null && custom != KeyEventResult.ignored) {
      return custom;
    }
    if (event is! KeyDownEvent && event is! KeyRepeatEvent) {
      return KeyEventResult.ignored;
    }
    final key = event.logicalKey;
    if (key == LogicalKeyboardKey.escape) {
      if (_menuOpen || widget.onClose == null) {
        return KeyEventResult.ignored;
      }
      // A held key closes one layer: the press that shut a menu must not go on to shut the dialog.
      if (event is KeyRepeatEvent) return KeyEventResult.handled;
      _close();
      return KeyEventResult.handled;
    }
    if (key != LogicalKeyboardKey.tab) {
      return KeyEventResult.ignored;
    }
    final focusable = _scope.traversalDescendants.where((n) => n.canRequestFocus && !n.skipTraversal).toList();
    if (focusable.isEmpty) {
      return KeyEventResult.handled;
    }
    final current = FocusManager.instance.primaryFocus;
    if (current != null && focusable.contains(current)) {
      return KeyEventResult.ignored;
    }
    final policy = WidgetOrderTraversalPolicy();
    final target = HardwareKeyboard.instance.isShiftPressed
        ? policy.findLastFocus(_scope, ignoreCurrentFocus: true)
        : policy.findFirstFocus(_scope, ignoreCurrentFocus: true);
    target?.requestFocus();
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    final viewport = MediaQuery.sizeOf(context);
    final pad = theme.space(4);
    final footer = widget.footer;
    final bodyHeight = widget.bodyHeight;
    final panelHeight = widget.panelHeight;
    Widget dialog = Container(
      clipBehavior: Clip.antiAlias,
      decoration: BoxDecoration(color: theme.surface, borderRadius: BorderRadius.circular(theme.radiusModal), boxShadow: GhShadows.xl2()),
      child: Column(
        mainAxisSize: panelHeight != null ? MainAxisSize.max : MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          GhModalHeader(
            icon: widget.icon,
            title: widget.title,
            titleMaxLines: widget.titleMaxLines,
            onClose: widget.showClose && widget.onClose != null ? _close : null,
          ),
          if (panelHeight != null)
            Expanded(child: GhCascadeItem(child: widget.child))
          else
            Flexible(
              child: GhCascadeItem(
                child: bodyHeight != null ? SizedBox(height: bodyHeight, child: widget.child) : GhScrollView(child: widget.child),
              ),
            ),
          ?widget.rawFooter,
          if (widget.error case final error? when error.isNotEmpty)
            Semantics(
              liveRegion: true,
              // A long error (a command's whole output) scrolls instead of pushing the footer out of the dialog.
              child: ConstrainedBox(
                constraints: BoxConstraints(maxHeight: math.max(theme.space(16), viewport.height * 0.25)),
                child: SingleChildScrollView(
                  child: Padding(
                    padding: EdgeInsets.fromLTRB(theme.space(6), theme.space(1), theme.space(6), theme.space(3)),
                    child: Row(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      spacing: theme.space(2),
                      children: [
                        Padding(
                          padding: EdgeInsets.only(top: theme.space(0.5)),
                          child: GhIcon(GhIcons.alertTriangle, size: theme.space(3.5), color: theme.danger),
                        ),
                        Expanded(
                          child: Text(
                            error,
                            style: theme.text(size: GhTextSize.xs, color: theme.dangerText, lineHeight: 1.5),
                          ),
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
          if (footer != null)
            DecoratedBox(
              decoration: BoxDecoration(
                border: Border(top: BorderSide(color: theme.line)),
              ),
              child: Padding(
                padding: EdgeInsets.all(theme.space(4)),
                child: Row(spacing: theme.space(2.5), children: [for (final part in footer) ghModalPart(part)]),
              ),
            ),
        ],
      ),
    );
    if (!widget.staticPreview) {
      dialog = GhPresenceLayerView(layer: GhPresenceSpecs.modalPanel, child: dialog);
    }
    return GhModalFocusProvider(
      handle: _handle,
      child: DefaultTextStyle(
        style: theme.text(),
        child: LayoutBuilder(
          builder: (context, constraints) {
            final maxHeight = math.max(0.0, math.min(viewport.height * 0.88, constraints.maxHeight - pad * 2));
            return Stack(
              fit: StackFit.expand,
              children: [
                GestureDetector(
                  behavior: HitTestBehavior.opaque,
                  onTap: widget.dismissOnBackdrop ? _close : null,
                  child: const ColoredBox(color: GhScrims.modal),
                ),
                Padding(
                  padding: EdgeInsets.all(pad),
                  child: Center(
                    child: ConstrainedBox(
                      constraints: BoxConstraints(maxWidth: theme.rem(widget.maxWidth.rem), maxHeight: maxHeight),
                      child: SizedBox(
                        width: double.infinity,
                        height: panelHeight == null ? null : math.min(panelHeight, maxHeight),
                        child: Semantics(
                          scopesRoute: true,
                          namesRoute: true,
                          explicitChildNodes: true,
                          label: widget.title,
                          child: FocusScope(
                            node: _scope,
                            onKeyEvent: _onKey,
                            child: FocusTraversalGroup(policy: WidgetOrderTraversalPolicy(), child: dialog),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ],
            );
          },
        ),
      ),
    );
  }
}

typedef GhModalRoute<T> = PuffModalRoute<T>;

const ghModalPart = puffModalPart;

Future<T?> showGhModal<T>(BuildContext context, WidgetBuilder builder, {bool useRootNavigator = true, RouteSettings? settings}) {
  final returnFocus = FocusManager.instance.primaryFocus;
  final navigator = Navigator.of(context, rootNavigator: useRootNavigator);
  final themes = InheritedTheme.capture(from: context, to: navigator.context);
  final direction = Directionality.maybeOf(context) ?? TextDirection.ltr;
  final uiSettings = GhUiSettings.of(context);
  final motion = GhMotion.of(context);
  return navigator.push(
    GhModalRoute<T>(
      settings: settings,
      motion: motion,
      builder: (routeContext) => themes.wrap(
        GhUiSettings(
          data: uiSettings,
          child: Directionality(
            textDirection: direction,
            child: GhModalReturnFocus(
              node: returnFocus,
              child: Builder(builder: builder),
            ),
          ),
        ),
      ),
    ),
  );
}

List<Widget> ghModalActions({required Widget primary, List<Widget> leading = const [], List<Widget> trailing = const []}) => [
  Expanded(
    child: _GhModalActions(leading: leading, trailing: trailing, primary: primary),
  ),
];

class _GhModalActions extends StatelessWidget {
  const _GhModalActions({required this.leading, required this.trailing, required this.primary});

  final List<Widget> leading;
  final List<Widget> trailing;
  final Widget primary;

  @override
  Widget build(BuildContext context) {
    final gap = GhTheme.of(context).space(2.5);
    final actions = OverflowBar(
      alignment: MainAxisAlignment.end,
      overflowAlignment: OverflowBarAlignment.end,
      spacing: gap,
      overflowSpacing: gap,
      children: [...trailing, primary],
    );
    if (leading.isEmpty) return Align(alignment: AlignmentDirectional.centerEnd, child: actions);
    return Row(
      mainAxisAlignment: MainAxisAlignment.spaceBetween,
      spacing: gap,
      children: [
        ...leading,
        Flexible(flex: 2, child: actions),
      ],
    );
  }
}
