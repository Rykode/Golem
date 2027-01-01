/// Folding open and shut. The motion itself is in the puff package.
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:puff/puff.dart';

import '../../design/design.dart';
import '../../motion/motion.dart';

typedef GhDisclosure = PuffDisclosure;
typedef GhDisclosureItem = PuffDisclosureItem;

class GhDisclosureChevron extends StatelessWidget {
  const GhDisclosureChevron({super.key, required this.open});

  final bool open;

  @override
  Widget build(BuildContext context) {
    final theme = GhTheme.of(context);
    final rtl = Directionality.of(context) == TextDirection.rtl;
    final motion = GhMotion.of(context);
    return ExcludeSemantics(
      child: AnimatedRotation(
        turns: open ? (rtl ? -0.25 : 0.25) : 0,
        duration: motion.css(GhDurations.iconTransform),
        curve: GhCurves.spring,
        child: Transform.rotate(
          angle: rtl ? math.pi : 0,
          child: GhIcon(GhIcons.chevronRight, size: theme.space(3), color: theme.muted),
        ),
      ),
    );
  }
}
