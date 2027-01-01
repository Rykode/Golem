/// What each icon does. The motion itself is in the puff package.
library;

import 'package:puff/puff.dart';

import 'fa_icon_data.dart';

typedef GhIconPose = PuffIconPose;
typedef GhIconAnimation = PuffIconAnimation;
typedef GhIconPlay = PuffIconPlay;

/// Every icon has its own motion, picked for what it shows. An icon that is
/// not listed gets a small pop.
GhIconAnimation ghIconMotionFor(FaIconData icon) => _motions[icon.name] ?? GhIconAnimation.pop;

const _motions = <String, GhIconAnimation>{
  'check': GhIconAnimation.pop,
  'check-circle': GhIconAnimation.pop,
  'circle-check': GhIconAnimation.pop,
  'circle-x': GhIconAnimation.wiggle,
  'x': GhIconAnimation.turnQuarter,
  'plus': GhIconAnimation.turnQuarter,
  'minus': GhIconAnimation.pop,
  'chevron-up': GhIconAnimation.nudgeUp,
  'chevron-down': GhIconAnimation.nudgeDown,
  'chevron-left': GhIconAnimation.nudgeLeft,
  'chevron-right': GhIconAnimation.nudgeRight,
  'chevrons-left': GhIconAnimation.nudgeLeft,
  'arrow-up': GhIconAnimation.nudgeUp,
  'arrow-up-down': GhIconAnimation.wiggle,
  'external-link': GhIconAnimation.launch,
  'refresh': GhIconAnimation.spin,
  'spinner': GhIconAnimation.spin,
  'more': GhIconAnimation.wiggle,
  'grip': GhIconAnimation.wiggle,
  'search': GhIconAnimation.tilt,
  'filter': GhIconAnimation.pop,
  'download': GhIconAnimation.nudgeDown,
  'cloud-arrow-down': GhIconAnimation.nudgeDown,
  'import': GhIconAnimation.nudgeRight,
  'play': GhIconAnimation.nudgeRight,
  'pause': GhIconAnimation.pop,
  'gear': GhIconAnimation.turnEighth,
  'sun': GhIconAnimation.turnEighth,
  'moon': GhIconAnimation.tilt,
  'clock': GhIconAnimation.spin,
  'history': GhIconAnimation.spin,
  'stopwatch': GhIconAnimation.wiggle,
  'bell': GhIconAnimation.ring,
  'bug': GhIconAnimation.wiggle,
  'bomb': GhIconAnimation.wiggle,
  'heart': GhIconAnimation.beat,
  'star': GhIconAnimation.spin,
  'info': GhIconAnimation.pop,
  'alert-triangle': GhIconAnimation.wiggle,
  'lock': GhIconAnimation.hop,
  'eye': GhIconAnimation.blink,
  'eye-slash': GhIconAnimation.blink,
  'pin': GhIconAnimation.tilt,
  'rocket': GhIconAnimation.rise,
  'folder': GhIconAnimation.hop,
  'folder-plus': GhIconAnimation.hop,
  'house': GhIconAnimation.hop,
  'store': GhIconAnimation.hop,
  'briefcase': GhIconAnimation.hop,
  'trash': GhIconAnimation.wiggle,
  'pencil': GhIconAnimation.tilt,
  'plug': GhIconAnimation.nudgeRight,
  'wifi-off': GhIconAnimation.wiggle,
  'dumbbell': GhIconAnimation.wiggle,
  'gamepad': GhIconAnimation.wiggle,
  'flask': GhIconAnimation.tilt,
  'graduation-cap': GhIconAnimation.hop,
  'language': GhIconAnimation.spin,
  'palette': GhIconAnimation.tilt,
  'book': GhIconAnimation.pop,
  'book-open': GhIconAnimation.pop,
};
