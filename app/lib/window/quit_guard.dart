/// Asks before closing the app over unfinished work. Installed by the shell; a quit with no
/// hook installed goes ahead.
Future<bool> Function()? quitConfirm;
