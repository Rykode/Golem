/// The motion itself is in the puff package; these are its names here.
library;

import 'package:flutter/widgets.dart';
import 'package:puff/puff.dart';

import '../src/ui_transition.dart';

typedef GhShellIntroTiming = PuffShellIntroTiming;
typedef GhIntroTrackSpec = PuffIntroTrackSpec;
typedef GhIntroRole = PuffIntroRole;
typedef GhShellIntroState = PuffShellIntroState;
typedef GhIntroTitleBar = PuffIntroTitleBar;
typedef GhIntroPart = PuffIntroPart;
typedef GhIntroSidebar = PuffIntroSidebar;
typedef GhIntroItem = PuffIntroItem;
typedef GhLetterRow = PuffLetterRow;
typedef GhLetterRise = PuffLetterRise;
typedef GhRingPulseTiming = PuffRingPulseTiming;
typedef GhRingPulse = PuffRingPulse;
typedef GhRingFrame = PuffRingFrame;
typedef GhMagnetTiming = PuffMagnetTiming;
typedef GhMagneticArea = PuffMagneticArea;
typedef GhMagnet = PuffMagnet;
typedef GhWelcomeIntroPoses = PuffWelcomeIntroPoses;
typedef GhWelcomeIntroTimeline = PuffWelcomeIntroTimeline;

const ghLetterFrom = puffLetterFrom;
const ghStaggerTracks = puffStaggerTracks;
const ghRingFrame = puffRingFrame;
const ghMagnetTarget = puffMagnetTarget;

/// The window arriving, once. Skipped when the onboarding has just handed over to it.
class GhShellIntro extends StatefulWidget {
  const GhShellIntro({super.key, this.enabled = true, this.replay, this.onDone, required this.child});

  final bool enabled;
  final Object? replay;
  final VoidCallback? onDone;
  final Widget child;

  @override
  State<GhShellIntro> createState() => _GhShellIntroState();
}

class _GhShellIntroState extends State<GhShellIntro> {
  final bool _handedOff = GhUiTransition.consumeShellIntroHandOff();
  late final Object? _first = widget.replay;

  @override
  Widget build(BuildContext context) => PuffShellIntro(
    enabled: widget.enabled && !(_handedOff && widget.replay == _first),
    replay: widget.replay,
    onDone: widget.onDone,
    child: widget.child,
  );
}
