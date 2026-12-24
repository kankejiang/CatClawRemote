#ifndef RUNNER_MZ_FILE_DIALOG_H_
#define RUNNER_MZ_FILE_DIALOG_H_

namespace flutter {
class FlutterEngine;
}

// Registers the `catclaw/file_dialog` method channel (`pickFile` opens the
// native Windows open-file dialog and returns the selected path or null).
void RegisterMzFileDialog(flutter::FlutterEngine* engine);

#endif  // RUNNER_MZ_FILE_DIALOG_H_
