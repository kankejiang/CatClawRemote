#ifndef MZ_FILE_DIALOG_H_
#define MZ_FILE_DIALOG_H_

#include <flutter_linux/flutter_linux.h>

#ifdef __cplusplus
extern "C" {
#endif

// Registers the `catclaw/file_dialog` method channel (`pickFile` opens a native
// GTK file chooser and returns the selected absolute path or null).
void mz_file_dialog_register(FlPluginRegistry* registry);

#ifdef __cplusplus
}
#endif

#endif  // MZ_FILE_DIALOG_H_
