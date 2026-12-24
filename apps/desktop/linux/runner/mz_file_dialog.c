#include "mz_file_dialog.h"

#include <gtk/gtk.h>
#include <string.h>

// ---- `catclaw/file_dialog` 方法通道（T4.8/L11 图形文件选择器） ----
//
// 仅在用户点击「选择文件」时弹出系统 GTK 文件选择对话框，返回所选文件的本地路径；
// 取消或未选择时返回 null，不读取文件内容、不访问其它目录。

static void file_dialog_method_call_cb(FlMethodChannel* channel,
                                       FlMethodCall* method_call,
                                       gpointer user_data) {
  (void)channel;
  (void)user_data;
  const gchar* method = fl_method_call_get_name(method_call);
  g_autoptr(FlMethodResponse) response = NULL;

  if (strcmp(method, "pickFile") == 0) {
    const gchar* title = "选择文件";
    FlValue* args = fl_method_call_get_args(method_call);
    if (args != NULL && fl_value_get_type(args) == FL_VALUE_TYPE_MAP) {
      FlValue* value = fl_value_lookup_string(args, "title");
      if (value != NULL && fl_value_get_type(value) == FL_VALUE_TYPE_STRING) {
        const gchar* requested = fl_value_get_string(value);
        if (requested != NULL && requested[0] != '\0') {
          title = requested;
        }
      }
    }
    GtkWidget* dialog = gtk_file_chooser_dialog_new(
        title, NULL, GTK_FILE_CHOOSER_ACTION_OPEN, "_取消", GTK_RESPONSE_CANCEL,
        "_打开", GTK_RESPONSE_ACCEPT, NULL);
    gtk_file_chooser_set_select_multiple(GTK_FILE_CHOOSER(dialog), FALSE);
    gtk_file_chooser_set_local_only(GTK_FILE_CHOOSER(dialog), TRUE);
    gtk_window_set_modal(GTK_WINDOW(dialog), TRUE);
    // 将对话框关联到当前活动窗口（若存在），便于窗口管理器居中与保持模态。
    GList* toplevels = gtk_window_list_toplevels();
    for (GList* item = toplevels; item != NULL; item = item->next) {
      GtkWindow* window = GTK_WINDOW(item->data);
      if (window != GTK_WINDOW(dialog) && gtk_widget_get_visible(GTK_WIDGET(window))) {
        gtk_window_set_transient_for(GTK_WINDOW(dialog), window);
        break;
      }
    }
    g_list_free(toplevels);

    const gint result = gtk_dialog_run(GTK_DIALOG(dialog));
    g_autoptr(FlValue) selected = NULL;
    if (result == GTK_RESPONSE_ACCEPT) {
      g_autofree gchar* filename =
          gtk_file_chooser_get_filename(GTK_FILE_CHOOSER(dialog));
      if (filename != NULL && filename[0] != '\0') {
        selected = fl_value_new_string(filename);
      }
    }
    gtk_widget_destroy(dialog);
    response = FL_METHOD_RESPONSE(fl_method_success_response_new(selected));
  } else {
    response = FL_METHOD_RESPONSE(fl_method_not_implemented_response_new());
  }

  if (response != NULL) {
    g_autoptr(GError) error = NULL;
    if (!fl_method_call_respond(method_call, response, &error)) {
      g_warning("mz_file_dialog: 响应方法调用失败: %s",
                error != NULL ? error->message : "未知错误");
    }
  }
}

void mz_file_dialog_register(FlPluginRegistry* registry) {
  FlPluginRegistrar* registrar = fl_plugin_registry_get_registrar_for_plugin(
      registry, "MzFileDialog");
  FlBinaryMessenger* messenger = fl_plugin_registrar_get_messenger(registrar);
  g_autoptr(FlStandardMethodCodec) codec = fl_standard_method_codec_new();
  FlMethodChannel* channel = fl_method_channel_new(
      messenger, "catclaw/file_dialog", FL_METHOD_CODEC(codec));
  fl_method_channel_set_method_call_handler(channel, file_dialog_method_call_cb,
                                            NULL, NULL);
  g_debug("mz_file_dialog: 已注册 catclaw/file_dialog 文件选择通道");
}
