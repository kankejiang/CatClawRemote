#ifndef RUNNER_MZ_TEXTURE_BRIDGE_H_
#define RUNNER_MZ_TEXTURE_BRIDGE_H_

namespace flutter {
class FlutterEngine;
}

// Registers the `catclaw/texture` method channel and a pixel-buffer platform
// texture for the Windows runner (T4.3).
//
// Dart registers a session texture, marks new RGBA frames, and unregisters on
// session close; the native texture callback pulls the latest RGBA frame from
// the Rust FFI C ABI (`mz_ffi_copy_latest_rgba`) without copying through Dart.
void RegisterMzTextureBridge(flutter::FlutterEngine* engine);

#endif  // RUNNER_MZ_TEXTURE_BRIDGE_H_
