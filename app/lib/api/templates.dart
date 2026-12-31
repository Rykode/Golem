import '../src/rust/api/templates.dart' as rust;
import '../src/rust/api/types.dart';

abstract final class TemplatesApi {
  static Future<List<ProjectTemplate>> list() => rust.listTemplates();

  static Future<ProjectTemplate> saveAsTemplate(String projectId, String name, String description) =>
      rust.saveProjectAsTemplate(projectId: projectId, name: name, description: description);

  /// Removes the template from the app. The folder it came from is kept.
  static Future<void> delete(String templateId) => rust.deleteTemplate(templateId: templateId);

  /// Removes the template and sends the folder it came from to the system trash.
  static Future<void> deleteWithFolder(String templateId) => rust.deleteTemplateAndFolder(templateId: templateId);

  static Future<List<TemplateFileEntry>> getPreview(String templateId) => rust.getTemplatePreview(templateId: templateId);

  static Future<TemplateSyncResult> syncWithScanDir() => rust.syncTemplatesWithScanDir();
}
