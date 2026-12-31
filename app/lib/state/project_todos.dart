import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../api/project_todos.dart';
import '../logic/friendly_error.dart';
import '../logic/open_todos.dart';
import '../src/rust/api/types.dart';
import '../todos/todo_logic.dart';

@immutable
class ProjectTodosState {
  const ProjectTodosState({
    this.todos = const [],
    this.loaded = false,
    this.loading = true,
    this.error,
    this.saving = false,
    this.saveError,
  });

  final List<ProjectTodo> todos;
  final bool loaded;
  final bool loading;
  final String? error;
  final bool saving;
  final String? saveError;

  ProjectTodosState copyWith({
    List<ProjectTodo>? todos,
    bool? loaded,
    bool? loading,
    ValueGetter<String?>? error,
    bool? saving,
    ValueGetter<String?>? saveError,
  }) => ProjectTodosState(
    todos: todos ?? this.todos,
    loaded: loaded ?? this.loaded,
    loading: loading ?? this.loading,
    error: error != null ? error() : this.error,
    saving: saving ?? this.saving,
    saveError: saveError != null ? saveError() : this.saveError,
  );

  @override
  bool operator ==(Object other) =>
      other is ProjectTodosState &&
      identical(other.todos, todos) &&
      other.loaded == loaded &&
      other.loading == loading &&
      other.error == error &&
      other.saving == saving &&
      other.saveError == saveError;

  @override
  int get hashCode => Object.hash(identityHashCode(todos), loaded, loading, error, saving, saveError);
}

typedef TodosChange = List<ProjectTodo> Function(List<ProjectTodo> current);

final projectTodosProvider = NotifierProvider.autoDispose.family<ProjectTodosNotifier, ProjectTodosState, String>(ProjectTodosNotifier.new);

class ProjectTodosNotifier extends Notifier<ProjectTodosState> {
  ProjectTodosNotifier(this.projectId);

  final String projectId;
  final List<TodosChange> _failed = [];
  int _generation = 0;

  @override
  ProjectTodosState build() {
    final generation = ++_generation;
    scheduleMicrotask(() {
      if (generation == _generation && ref.mounted) unawaited(refresh());
    });
    return const ProjectTodosState();
  }

  void _set(ProjectTodosState Function(ProjectTodosState previous) update) {
    if (ref.mounted) state = update(state);
  }

  Future<void> refresh() async {
    final generation = _generation;
    _set((s) => s.copyWith(loading: true, error: () => null));
    try {
      final todos = await ProjectTodosApi.list(projectId);
      if (generation != _generation) return;
      _lastKnown = todos;
      _set((s) => s.copyWith(todos: todos, loaded: true, loading: false));
    } catch (error) {
      if (generation != _generation) return;
      // Keep whatever list we already have; an empty "loaded" list would let a later save wipe the file.
      _set((s) => s.copyWith(loading: false, error: () => friendlyError(error)));
    }
  }

  Future<void> _saveQueue = Future<void>.value();
  List<ProjectTodo>? _lastKnown;

  Future<T> _enqueue<T>(Future<T> Function() run) {
    final result = _saveQueue.then((_) => run());
    _saveQueue = result.then<void>((_) {}, onError: (Object _) {});
    return result;
  }

  // The provider is autoDispose: the panel can close while an earlier save is in flight, and
  // reading `state` then throws. Fall back to the last list this notifier saw or saved.
  List<ProjectTodo>? get _current => ref.mounted ? state.todos : _lastKnown;

  /// Applies [change] to the latest todos and saves, one save at a time, so two quick edits
  /// cannot overwrite each other with a list built from stale state.
  Future<bool> mutateTodos(TodosChange change, {bool rememberFailure = true}) => _enqueue(() async {
    final current = _current;
    if (current == null) return false;
    return saveTodos(change(current), change: change, rememberFailure: rememberFailure);
  });

  /// Writes only the fields [edited] changes from [original]. A retry leaves alone any of them that
  /// were saved differently in the meantime.
  Future<bool> editTodo(ProjectTodo original, ProjectTodo edited, {bool rememberFailure = true}) => mutateTodos((current) {
    final saved = _current?.where((todo) => todo.id == original.id).firstOrNull ?? original;
    final wanted = mergeEditedTodo(original: original, edited: saved, live: edited);
    return [
      for (final entry in current) entry.id == original.id ? mergeEditedTodo(original: original, edited: wanted, live: entry) : entry,
    ];
  }, rememberFailure: rememberFailure);

  /// Why the last save failed, for a caller whose view may be gone by the time it lands.
  String? lastSaveError;

  /// A failed save is remembered as [change] (by default: writing [nextTodos]) until [retrySave] lands it.
  Future<bool> saveTodos(List<ProjectTodo> nextTodos, {TodosChange? change, bool rememberFailure = true}) async {
    final error = await _write(nextTodos);
    lastSaveError = error;
    if (error == null) return true;
    if (rememberFailure) {
      _failed.add(change ?? (_) => nextTodos);
      _set((s) => s.copyWith(saveError: () => error));
    }
    return false;
  }

  /// Returns the error message, or null once the list is on disk.
  Future<String?> _write(List<ProjectTodo> nextTodos) async {
    _set((s) => s.copyWith(saving: true));
    try {
      final saved = await ProjectTodosApi.save(projectId, nextTodos);
      _lastKnown = saved;
      _set((s) => s.copyWith(todos: saved));
      notifyTodosChanged();
      return null;
    } catch (error) {
      return friendlyError(error);
    } finally {
      _set((s) => s.copyWith(saving: false));
    }
  }

  Future<TodoSyncResult> sync(bool scanComments) => _enqueue(() async {
    _set((s) => s.copyWith(saving: true));
    try {
      final result = await ProjectTodosApi.sync(projectId, scanComments);
      _lastKnown = result.todos;
      _set((s) => s.copyWith(todos: result.todos));
      notifyTodosChanged();
      return result;
    } finally {
      _set((s) => s.copyWith(saving: false));
    }
  });

  /// Replays the failed changes on top of the current list, so anything added since is kept.
  Future<bool> retrySave() => _enqueue(() async {
    final current = _current;
    if (current == null || _failed.isEmpty) return false;
    final error = await _write(_failed.fold(current, (todos, change) => change(todos)));
    if (error == null) _failed.clear();
    _set((s) => s.copyWith(saveError: () => error));
    return error == null;
  });
}
