//! 被控端 H.264 主机的送帧节流辅助（借鉴 Airhand 的「画面不变就不发帧、按画面时间不漂移」思路）。
//!
//! - [`FrameDeduper`]：只记住最近一次**成功写入视频轨**的完整 RGB 帧。新抓到的帧与它逐字节
//!   相同时，跳过缩放、RGB→NV12、编码和 RTP 发送；画面变化、编码器重建
//!   （[`FrameDeduper::reset`]）或收到关键帧请求时，主机侧无条件送一帧。
//! - [`next_frame_deadline`]：以计划时刻为基准推进帧间隔，处理耗时不会累积成帧率漂移；
//!   落后一整帧以上（处理太慢）时跳过错过的槽位而不是补发。

use std::time::Duration;

use mz_core::image::RgbImage;
use tokio::time::Instant;

/// 下一次送帧的计划时刻。
///
/// 正常情况沿用 `previous + interval`，固定节拍不会因为采集/编码耗时累积漂移；如果已经
/// 落后到下一个时刻也不在将来，说明这一轮处理超过了一个帧周期，直接以 `now + interval`
/// 重新起算，跳过错过的槽位而不是连续补帧（burst）。
#[must_use]
pub fn next_frame_deadline(previous: Instant, interval: Duration, now: Instant) -> Instant {
    let next = previous + interval;
    if next <= now {
        now + interval
    } else {
        next
    }
}

/// 记录最近一次成功送出的原始捕获帧，用来跳过内容未变化的帧。
#[derive(Default)]
pub struct FrameDeduper {
    last_sent: Option<RgbImage>,
}

impl FrameDeduper {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 当前画面是否与最近一次成功送出的画面不同（从未送出过时为 `true`）。
    #[must_use]
    pub fn is_new(&self, frame: &RgbImage) -> bool {
        self.last_sent.as_ref() != Some(frame)
    }

    /// 帧已成功写入视频轨后再调用：之后相同的画面会被跳过。
    pub fn mark_sent(&mut self, frame: RgbImage) {
        self.last_sent = Some(frame);
    }

    /// 重建编码器或重新开始统计时调用：下一帧无论是否与旧画面相同都必须送出。
    pub fn reset(&mut self) {
        self.last_sent = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(pixel: u8) -> RgbImage {
        RgbImage::new(2, 2, vec![pixel; 2 * 2 * 3]).unwrap()
    }

    #[test]
    fn deadline_advances_from_schedule_without_drift() {
        let start = Instant::now();
        let interval = Duration::from_millis(100);
        let first = next_frame_deadline(start, interval, start + Duration::from_millis(8));
        assert_eq!(first, start + interval);
        // 处理花了 30ms 也仍然是 200ms 这一拍，而不是 100 + 30 + 100。
        let second = next_frame_deadline(first, interval, first + Duration::from_millis(30));
        assert_eq!(second, start + interval * 2);
    }

    #[test]
    fn deadline_skips_missed_slots_instead_of_bursting() {
        let start = Instant::now();
        let interval = Duration::from_millis(100);
        let now = start + Duration::from_millis(350);
        assert_eq!(next_frame_deadline(start, interval, now), now + interval);
    }

    #[test]
    fn dedupe_skips_identical_frames_until_forced_reset() {
        let mut dedupe = FrameDeduper::new();
        let a = frame(1);
        assert!(dedupe.is_new(&a), "首帧必须发送");
        dedupe.mark_sent(a.clone());
        assert!(!dedupe.is_new(&a), "相同画面应跳过");
        assert!(dedupe.is_new(&frame(2)), "变化的画面必须发送");
        dedupe.reset();
        assert!(dedupe.is_new(&a), "重置后（新编码器/关键帧恢复）应再次发送");
    }

    #[test]
    fn failed_send_does_not_update_the_baseline() {
        let mut dedupe = FrameDeduper::new();
        dedupe.mark_sent(frame(1));
        let changed = frame(2);
        assert!(dedupe.is_new(&changed));
        assert!(dedupe.is_new(&changed), "没 mark_sent 之前下一拍仍应重试");
        dedupe.mark_sent(changed.clone());
        assert!(!dedupe.is_new(&changed));
    }
}
