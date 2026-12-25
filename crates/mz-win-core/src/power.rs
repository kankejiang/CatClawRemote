//! 远程会话期间阻止 Windows 休眠/熄屏（`SetThreadExecutionState`）。

use windows_sys::Win32::System::Power::{
    SetThreadExecutionState, ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED,
};

/// RAII 电源请求：存活期间要求系统与显示器保持唤醒，Drop 时恢复。
pub struct KeepAwake {
    active: bool,
}

impl KeepAwake {
    pub fn start() -> Self {
        let flags = ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED;
        let result = unsafe { SetThreadExecutionState(flags) };
        if result == 0 {
            tracing::warn!(
                error = %std::io::Error::last_os_error(),
                "设置远程会话保持唤醒失败"
            );
            Self { active: false }
        } else {
            tracing::info!("远程会话已阻止系统休眠/熄屏");
            Self { active: true }
        }
    }
}

impl Drop for KeepAwake {
    fn drop(&mut self) {
        if self.active {
            unsafe {
                SetThreadExecutionState(ES_CONTINUOUS);
            }
            tracing::info!("远程会话保持唤醒已释放");
        }
    }
}
