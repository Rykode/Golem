import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter/services.dart';
import 'package:puff/puff.dart';

import '../../design/design.dart';
import '../../motion/intro.dart';
import '../../motion/motion.dart';
import 'tooltip.dart';

@immutable
class GhStates {
  const GhStates({this.hovered = false, this.pressed = false, this.focused = false, this.disabled = false});

  final bool hovered;
  final bool pressed;
  final bool focused;
  final bool disabled;

  bool get active => hovered && !disabled;
  bool get highlighted => (hovered || focused) && !disabled;
}

enum GhFocusStyle { outline, ring, none }

class GhForcedStates extends InheritedWidget {
  const GhForcedStates({super.key, this.hovered = false, this.pressed = false, this.focused = false, required super.child});

  final bool hovered;
  final bool pressed;
  final bool focused;

  static GhForcedStates? maybeOf(BuildContext context) => context.dependOnInheritedWidgetOfExactType<GhForcedStates>();

  GhStates apply(GhStates states) => GhStates(
    hovered: states.hovered || hovered,
    pressed: states.pressed || (pressed && !states.disabled),
    focused: states.focused || focused,
    disabled: states.disabled,
  );

  @override
  bool updateShouldNotify(GhForcedStates oldWidget) =>
      hovered != oldWidget.hovered || pressed != oldWidget.pressed || focused != oldWidget.focused;
}

class GhFieldName extends InheritedWidget {
  const GhFieldName({super.key, required this.name, required super.child});

  final String name;

  static String? of(BuildContext context) => context.dependOnInheritedWidgetOfExactType<GhFieldName>()?.name;

  @override
  bool updateShouldNotify(GhFieldName oldWidget) => oldWidget.name != name;
}

class GhPressable extends StatefulWidget {
  const GhPressable({
    super.key,
    required this.builder,
    this.onPressed,
    this.onLongPress,
    this.onSecondaryTapUp,
    this.focusNode,
    this.autofocus = false,
    this.focusStyle = GhFocusStyle.ring,
    this.borderRadius,
    this.cursor,
    this.disabledCursor = SystemMouseCursors.basic,
    this.semanticLabel,
    this.semanticValue,
    this.excludeChildSemantics = false,
    this.tooltip,
    this.button = true,
    this.toggled,
    this.checked,
    this.mixed,
    this.selected,
    this.expanded,
    this.canRequestFocus = true,
    this.disabledOpacity = 0.4,
    this.shortcuts,
    this.pressMotion = true,
    this.ripple = true,
    this.rippleColor,
  });

  final Widget Function(BuildContext context, GhStates states) builder;
  final VoidCallback? onPressed;
  final VoidCallback? onLongPress;
  final GestureTapUpCallback? onSecondaryTapUp;
  final FocusNode? focusNode;
  final bool autofocus;
  final GhFocusStyle focusStyle;
  final BorderRadius? borderRadius;
  final MouseCursor? cursor;
  final MouseCursor disabledCursor;
  final String? semanticLabel;
  final String? semanticValue;
  final bool excludeChildSemantics;
  final String? tooltip;
  final bool button;
  final bool? toggled;
  final bool? checked;
  final bool? mixed;
  final bool? selected;
  final bool? expanded;
  final bool canRequestFocus;
  final double? disabledOpacity;
  final Map<ShortcutActivator, Intent>? shortcuts;
  final bool pressMotion;
  final bool ripple;
  final Color? rippleColor;

  @override
  State<GhPressable> createState() => _GhPressableState();
}

class _GhPressableState extends State<GhPressable> {
  bool _hovered = false;
  bool _pressed = false;
  bool _focused = false;
  int _pulse = 0;

  bool get _enabled => widget.onPressed != null;

  @override
  void initState() {
    super.initState();
    GhInputModality.ensureInstalled();
    GhInputModality.keyboard.addListener(_modalityChanged);
  }

  @override
  void dispose() {
    GhInputModality.keyboard.removeListener(_modalityChanged);
    super.dispose();
  }

  void _modalityChanged() {
    if (_focused && mounted) setState(() {});
  }

  void _activate() {
    if (_enabled) {
      widget.onPressed!();
    }
  }

  void _keyActivate() {
    if (!_enabled) {
      return;
    }
    if (widget.pressMotion) {
      setState(() => _pulse += 1);
    }
    widget.onPressed!();
  }

  @override
  void didUpdateWidget(GhPressable oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!_enabled && (_pressed || _hovered)) {
      _pressed = false;
    }
  }

  @override
  Widget build(BuildContext context) {
    final enabled = _enabled;
    final raw = GhStates(
      hovered: _hovered,
      pressed: _pressed && enabled,
      focused: _focused && GhInputModality.keyboard.value,
      disabled: !enabled,
    );
    final states = GhForcedStates.maybeOf(context)?.apply(raw) ?? raw;
    Widget child = GhIconPlay(enabled: enabled, child: widget.builder(context, states));
    if (widget.excludeChildSemantics) {
      child = ExcludeSemantics(child: child);
    }
    if (widget.focusStyle != GhFocusStyle.none) {
      child = GhFocusRing(
        visible: states.focused && enabled,
        style: widget.focusStyle,
        borderRadius: widget.borderRadius ?? BorderRadius.zero,
        child: child,
      );
    }
    child = GhPressMotion(
      enabled: enabled && widget.pressMotion,
      ripple: widget.ripple,
      rippleColor: widget.rippleColor ?? DefaultTextStyle.of(context).style.color ?? GhTheme.of(context).ink,
      borderRadius: widget.borderRadius,
      pulse: _pulse,
      child: child,
    );
    if (!enabled && widget.disabledOpacity != null) {
      child = Opacity(opacity: widget.disabledOpacity!, child: child);
    }
    child = FocusableActionDetector(
      enabled: enabled,
      focusNode: widget.focusNode,
      autofocus: widget.autofocus,
      descendantsAreFocusable: true,
      shortcuts: widget.shortcuts,
      mouseCursor: enabled ? (widget.cursor ?? SystemMouseCursors.click) : widget.disabledCursor,
      onShowHoverHighlight: (value) => setState(() => _hovered = value),
      onShowFocusHighlight: (value) => setState(() => _focused = value),
      actions: {
        ActivateIntent: CallbackAction<ActivateIntent>(
          onInvoke: (_) {
            _keyActivate();
            return null;
          },
        ),
        ButtonActivateIntent: CallbackAction<ButtonActivateIntent>(
          onInvoke: (_) {
            _keyActivate();
            return null;
          },
        ),
      },
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTapDown: enabled ? (_) => setState(() => _pressed = true) : null,
        onTapUp: enabled ? (_) => setState(() => _pressed = false) : null,
        onTapCancel: enabled ? () => setState(() => _pressed = false) : null,
        onTap: enabled ? _activate : null,
        onLongPress: enabled ? widget.onLongPress : null,
        onSecondaryTapUp: widget.onSecondaryTapUp,
        child: child,
      ),
    );
    if (!widget.canRequestFocus) {
      child = ExcludeFocus(child: child);
    }
    child = Semantics(
      button: widget.button,
      enabled: enabled,
      label: widget.semanticLabel,
      value: widget.semanticValue,
      toggled: widget.toggled,
      checked: widget.checked,
      mixed: widget.mixed,
      selected: widget.selected,
      expanded: widget.expanded,
      child: child,
    );
    final tooltip = widget.tooltip;
    if (tooltip != null && tooltip.isNotEmpty) {
      child = GhTooltip(message: tooltip, child: child);
    }
    child = GhNoDrag(child: child);
    if (GhIntroItem.participates(context)) {
      child = GhIntroItem(child: child);
    }
    return child;
  }
}

/// Whether the last input was the keyboard. Flutter keeps "traditional" focus highlights after a
/// mouse click, so programmatic focus (a menu's first row, an autofocused button, a settings rail
/// item that was just clicked) would otherwise show a ring with no keyboard involved. Like
/// `:focus-visible` on the web: the ring shows after navigation keys, and hides on a pointer press.
abstract final class GhInputModality {
  static final ValueNotifier<bool> keyboard = ValueNotifier<bool>(false);
  static bool _installed = false;

  static final Set<LogicalKeyboardKey> _navigationKeys = {
    LogicalKeyboardKey.tab,
    LogicalKeyboardKey.arrowUp,
    LogicalKeyboardKey.arrowDown,
    LogicalKeyboardKey.arrowLeft,
    LogicalKeyboardKey.arrowRight,
    LogicalKeyboardKey.home,
    LogicalKeyboardKey.end,
    LogicalKeyboardKey.space,
    LogicalKeyboardKey.enter,
  };

  static void ensureInstalled() {
    if (_installed) return;
    _installed = true;
    HardwareKeyboard.instance.addHandler((event) {
      if (event is KeyDownEvent && _navigationKeys.contains(event.logicalKey)) keyboard.value = true;
      return false;
    });
    GestureBinding.instance.pointerRouter.addGlobalRoute((event) {
      if (event is PointerDownEvent) keyboard.value = false;
    });
  }
}

class GhFocusRing extends StatelessWidget {
  const GhFocusRing({
    super.key,
    required this.visible,
    required this.child,
    this.style = GhFocusStyle.ring,
    this.borderRadius = BorderRadius.zero,
  });

  final bool visible;
  final GhFocusStyle style;
  final BorderRadius borderRadius;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    // The painter is swapped, never the widget structure, so showing the ring does not rebuild
    // the child's state. It paints over the child without taking any layout space.
    GhInputModality.ensureInstalled();
    final theme = GhTheme.of(context);
    return ValueListenableBuilder<bool>(
      valueListenable: GhInputModality.keyboard,
      child: child,
      builder: (context, keyboard, child) {
        final painter = visible && keyboard && style != GhFocusStyle.none
            ? _GhFocusRingPainter(
                // On light presets the plain accent is too faint against the surface to see.
                color: ghReadable(theme.accentBright, theme.base, toward: theme.ink, minRatio: 3),
                radius: borderRadius == BorderRadius.zero ? BorderRadius.circular(theme.radiusSm) : borderRadius,
                outside: style == GhFocusStyle.ring,
              )
            : null;
        return CustomPaint(foregroundPainter: painter, child: child);
      },
    );
  }
}

class _GhFocusRingPainter extends CustomPainter {
  const _GhFocusRingPainter({required this.color, required this.radius, required this.outside});

  static const double _width = 2;

  final Color color;
  final BorderRadius radius;
  final bool outside;

  @override
  void paint(Canvas canvas, Size size) {
    // A ring sits just outside the control's edge; an outline is drawn inside it, for controls
    // that sit flush against their neighbours or a clipping parent.
    final inflate = outside ? _width / 2 + 1 : -_width / 2;
    final rrect = radius.toRRect(Offset.zero & size).inflate(inflate);
    canvas.drawRRect(
      rrect,
      Paint()
        ..style = PaintingStyle.stroke
        ..strokeWidth = _width
        ..color = color,
    );
  }

  @override
  bool shouldRepaint(_GhFocusRingPainter old) => old.color != color || old.radius != radius || old.outside != outside;
}

class GhIconMotionScale extends StatelessWidget {
  const GhIconMotionScale({super.key, required this.states, required this.child, this.enabled = true});

  final GhStates states;
  final Widget child;
  final bool enabled;

  @override
  Widget build(BuildContext context) {
    final scale = !enabled || states.disabled
        ? 1.0
        : states.pressed
        ? GhIconMotion.pressScale
        : states.hovered
        ? GhIconMotion.hoverScale
        : 1.0;
    return AnimatedScale(
      scale: scale,
      duration: GhMotion.of(context).css(states.pressed ? GhDurations.iconPress : GhDurations.iconTransform),
      curve: GhCurves.spring,
      child: child,
    );
  }
}

class GhBrightness extends StatelessWidget {
  const GhBrightness({super.key, required this.amount, required this.child});

  final double amount;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    if (amount == 1) {
      return child;
    }
    return ColorFiltered(
      colorFilter: ColorFilter.matrix([amount, 0, 0, 0, 0, 0, amount, 0, 0, 0, 0, 0, amount, 0, 0, 0, 0, 0, 1, 0]),
      child: child,
    );
  }
}

class GhAnimatedBox extends StatelessWidget {
  const GhAnimatedBox({
    super.key,
    this.color,
    this.border,
    this.borderRadius,
    this.boxShadow,
    this.padding,
    this.width,
    this.height,
    this.constraints,
    this.alignment,
    this.clip = false,
    this.duration = GhDurations.interactive,
    required this.child,
  });

  final Color? color;
  final BoxBorder? border;
  final BorderRadius? borderRadius;
  final List<BoxShadow>? boxShadow;
  final EdgeInsetsGeometry? padding;
  final double? width;
  final double? height;
  final BoxConstraints? constraints;
  final AlignmentGeometry? alignment;
  final bool clip;
  final Duration duration;
  final Widget? child;

  @override
  Widget build(BuildContext context) {
    return AnimatedContainer(
      duration: GhMotion.of(context).css(duration),
      curve: GhCurves.outExpo,
      width: width,
      height: height,
      constraints: constraints,
      alignment: alignment,
      padding: padding,
      clipBehavior: clip && borderRadius != null ? Clip.antiAlias : Clip.none,
      decoration: BoxDecoration(color: color, border: border, borderRadius: borderRadius, boxShadow: boxShadow),
      child: child,
    );
  }
}

class GhAnimatedText extends StatelessWidget {
  const GhAnimatedText(this.text, {super.key, required this.style, this.maxLines, this.overflow, this.textAlign});

  final String text;
  final TextStyle style;
  final int? maxLines;
  final TextOverflow? overflow;
  final TextAlign? textAlign;

  @override
  Widget build(BuildContext context) {
    return AnimatedDefaultTextStyle(
      style: style,
      duration: GhMotion.of(context).css(GhDurations.color),
      curve: GhCurves.outExpo,
      child: Text(text, maxLines: maxLines, overflow: overflow, textAlign: textAlign),
    );
  }
}

class GhAnimatedIcon extends StatelessWidget {
  const GhAnimatedIcon(this.icon, {super.key, required this.color, required this.size, this.faded = false});

  final FaIconData icon;
  final Color color;
  final double size;
  final bool faded;

  @override
  Widget build(BuildContext context) {
    return TweenAnimationBuilder<Color?>(
      tween: ColorTween(end: color),
      duration: GhMotion.of(context).css(GhDurations.color),
      curve: GhCurves.outExpo,
      builder: (context, value, _) => GhIcon(icon, size: size, color: value, faded: faded),
    );
  }
}

const ghActivateShortcuts = <ShortcutActivator, Intent>{
  SingleActivator(LogicalKeyboardKey.enter): ActivateIntent(),
  SingleActivator(LogicalKeyboardKey.numpadEnter): ActivateIntent(),
  SingleActivator(LogicalKeyboardKey.space): ActivateIntent(),
};

typedef GhPressTiming = PuffPressTiming;
typedef GhNoRipple = PuffNoRipple;
typedef GhPressMotion = PuffPressMotion;
typedef GhPressMotionState = PuffPressMotionState;
typedef GhSpinTiming = PuffSpinTiming;
typedef GhSpin = PuffSpin;
typedef GhSpinState = PuffSpinState;

const ghRippleDiameter = puffRippleDiameter;

class GhNoDrag extends StatelessWidget {
  const GhNoDrag({super.key, required this.child});

  static const marker = 'gh-no-drag';

  final Widget child;

  @override
  Widget build(BuildContext context) => MetaData(metaData: marker, child: child);
}

bool ghHitsControl(Offset position, int viewId, RenderObject? self) {
  final result = HitTestResult();
  WidgetsBinding.instance.hitTestInView(result, position, viewId);
  for (final entry in result.path) {
    final target = entry.target;
    if (identical(target, self)) return false;
    if (target is RenderMetaData && target.metaData == GhNoDrag.marker) return true;
    if (target is RenderEditable) return true;
  }
  return false;
}
