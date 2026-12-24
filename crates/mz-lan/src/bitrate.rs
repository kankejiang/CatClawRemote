//! 视频目标码率自适应策略：
//! - 优先跟随 `mz-lan` 中 TWCC/GCC 给出的带宽估计（按当前画质档位目标码率封顶）；
//! - GCC 估计缺失或过期时，按接收端 RTCP Receiver Report 丢包率与样本写入阻塞保守回退；
//! - 拥塞解除后逐步恢复到当前画质档位目标码率。

use std::time::{Duration, Instant};

/// 自适应目标码率下限（bps）。
pub const MIN_ADAPTIVE_BITRATE_BPS: u32 = 300_000;
/// 两次调整编码器码率之间的最短间隔。
const APPLY_INTERVAL: Duration = Duration::from_millis(500);
/// GCC 估计超过该时间未更新则视为过期，改用 RR/发送队列回退。
const GCC_STALE_AFTER: Duration = Duration::from_secs(3);
/// 目标变化小于该比例时忽略，避免频繁修改编码器参数。
const MIN_CHANGE_RATIO: f64 = 0.05;
/// 单帧写入耗时超过 `max(帧间隔 * 2, 150ms)` 视为发送队列/链路阻塞。
const SEND_BLOCK_MIN: Duration = Duration::from_millis(150);
/// 发送阻塞信号有效期。
const SEND_BLOCK_WINDOW: Duration = Duration::from_secs(1);
/// RR 丢包率超过该值触发降码率。
const RR_HIGH_LOSS: f32 = 0.08;
/// RR 丢包率超过该值视为严重拥塞，更大幅度降码率。
const RR_SEVERE_LOSS: f32 = 0.20;
/// RR 丢包率低于该值视为链路健康，可逐步恢复。
const RR_LOW_LOSS: f32 = 0.02;
/// 降码率后至少等待该时间才允许恢复，避免抖动。
const RECOVER_COOLDOWN: Duration = Duration::from_secs(2);
/// 恢复时每次提升比例（至少 50 kbps）。
const RECOVER_GAIN: f64 = 0.10;

/// 一次码率调整结果。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BitrateUpdate {
    /// 调整后的目标码率（bps）。
    pub bitrate_bps: u32,
    /// 触发原因：`gcc` / `rr-loss` / `send-queue` / `recover`。
    pub reason: &'static str,
}

/// 单路视频码率自适应状态机（由主机会话循环按帧驱动）。
pub struct AdaptiveBitrate {
    base_bps: u32,
    min_bps: u32,
    current_bps: u32,
    last_apply_at: Option<Instant>,
    last_decrease_at: Option<Instant>,
    gcc_target: Option<u32>,
    gcc_seen_at: Option<Instant>,
    rr_loss: Option<f32>,
    rr_seen_at: Option<Instant>,
    send_blocked_at: Option<Instant>,
}

impl AdaptiveBitrate {
    /// 以当前画质档位目标码率 `base_bps` 为上限创建控制器。
    pub fn new(base_bps: u32) -> Self {
        let base = base_bps.max(MIN_ADAPTIVE_BITRATE_BPS);
        Self {
            base_bps: base,
            min_bps: MIN_ADAPTIVE_BITRATE_BPS.min(base),
            current_bps: base,
            last_apply_at: None,
            last_decrease_at: None,
            gcc_target: None,
            gcc_seen_at: None,
            rr_loss: None,
            rr_seen_at: None,
            send_blocked_at: None,
        }
    }

    pub fn base_bps(&self) -> u32 {
        self.base_bps
    }

    pub fn current_bps(&self) -> u32 {
        self.current_bps
    }

    /// 记录一次 TWCC/GCC 带宽估计更新。
    pub fn observe_gcc(&mut self, now: Instant, target_bps: u32) {
        self.gcc_target = Some(target_bps);
        self.gcc_seen_at = Some(now);
    }

    /// 记录一次接收端 RTCP Receiver Report 丢包率（0.0–1.0）。
    pub fn observe_receiver_report(&mut self, now: Instant, fraction_lost: f32) {
        self.rr_loss = Some(fraction_lost.clamp(0.0, 1.0));
        self.rr_seen_at = Some(now);
    }

    /// 记录一次视频样本写入耗时，超过阈值时标记发送阻塞。
    pub fn observe_send_time(&mut self, now: Instant, elapsed: Duration, frame_interval: Duration) {
        let threshold = (frame_interval * 2).max(SEND_BLOCK_MIN);
        if elapsed > threshold {
            self.send_blocked_at = Some(now);
        }
    }

    fn fresh_gcc(&self, now: Instant) -> Option<u32> {
        let seen = self.gcc_seen_at?;
        (now.saturating_duration_since(seen) <= GCC_STALE_AFTER)
            .then_some(self.gcc_target)
            .flatten()
    }

    fn fresh_rr_loss(&self, now: Instant) -> Option<f32> {
        let seen = self.rr_seen_at?;
        (now.saturating_duration_since(seen) <= GCC_STALE_AFTER)
            .then_some(self.rr_loss)
            .flatten()
    }

    fn can_apply(&self, now: Instant) -> bool {
        self.last_apply_at
            .is_none_or(|last| now.saturating_duration_since(last) >= APPLY_INTERVAL)
    }

    /// 推进状态机并返回本次应下发给编码器的码率变化（无变化返回 `None`）。
    pub fn tick(&mut self, now: Instant) -> Option<BitrateUpdate> {
        if !self.can_apply(now) {
            return None;
        }
        let gcc = self.fresh_gcc(now);
        let rr_loss = self.fresh_rr_loss(now);
        let blocked = self.send_blocked_at.is_some_and(|at| {
            now.saturating_duration_since(at) <= SEND_BLOCK_WINDOW
        });

        let (mut target, reason) = if let Some(gcc) = gcc {
            (gcc, "gcc")
        } else if let Some(loss) = rr_loss.filter(|loss| *loss > RR_HIGH_LOSS) {
            let factor = if loss > RR_SEVERE_LOSS { 0.70 } else { 0.80 };
            (scaled(self.current_bps, factor), "rr-loss")
        } else if blocked {
            (scaled(self.current_bps, 0.85), "send-queue")
        } else if self.current_bps < self.base_bps
            && self
                .last_decrease_at
                .is_none_or(|at| now.saturating_duration_since(at) >= RECOVER_COOLDOWN)
            && rr_loss.is_none_or(|loss| loss < RR_LOW_LOSS)
        {
            let gain = ((self.current_bps as f64) * RECOVER_GAIN) as u32;
            (
                self.current_bps.saturating_add(gain.max(50_000)),
                "recover",
            )
        } else {
            return None;
        };
        target = target.clamp(self.min_bps, self.base_bps);
        if target == self.current_bps {
            return None;
        }
        let change = (target as f64 - self.current_bps as f64).abs()
            / (self.current_bps as f64).max(1.0);
        if change < MIN_CHANGE_RATIO && target != self.base_bps && target != self.min_bps {
            return None;
        }
        if target < self.current_bps {
            self.last_decrease_at = Some(now);
        }
        self.current_bps = target;
        self.last_apply_at = Some(now);
        if reason == "send-queue" {
            self.send_blocked_at = None;
        }
        Some(BitrateUpdate {
            bitrate_bps: target,
            reason,
        })
    }
}

fn scaled(bps: u32, factor: f64) -> u32 {
    ((bps as f64) * factor).round().clamp(0.0, u32::MAX as f64) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_gcc_target_clamped_between_floor_and_base() {
        let now = Instant::now();
        let mut abr = AdaptiveBitrate::new(2_600_000);
        assert_eq!(abr.current_bps(), 2_600_000);

        // 拥塞：GCC 目标低于当前码率，立即降码率。
        abr.observe_gcc(now, 1_560_000);
        let update = abr.tick(now).expect("应下调码率");
        assert_eq!(update.bitrate_bps, 1_560_000);
        assert_eq!(update.reason, "gcc");
        assert_eq!(abr.current_bps(), 1_560_000);

        // 500ms 内不重复调整。
        abr.observe_gcc(now + Duration::from_millis(200), 1_200_000);
        assert!(abr.tick(now + Duration::from_millis(200)).is_none());

        // 恢复：GCC 目标高于画质档位时封顶到 base。
        abr.observe_gcc(now + Duration::from_millis(600), 9_000_000);
        let update = abr.tick(now + Duration::from_millis(600)).unwrap();
        assert_eq!(update.bitrate_bps, 2_600_000);
        assert_eq!(update.reason, "gcc");

        // 极端拥塞时不低于下限。
        abr.observe_gcc(now + Duration::from_millis(1_200), 10_000);
        let update = abr.tick(now + Duration::from_millis(1_200)).unwrap();
        assert_eq!(update.bitrate_bps, MIN_ADAPTIVE_BITRATE_BPS);
    }

    #[test]
    fn ignores_tiny_gcc_changes() {
        let now = Instant::now();
        let mut abr = AdaptiveBitrate::new(2_000_000);
        abr.observe_gcc(now, 1_950_000);
        assert!(
            abr.tick(now).is_none(),
            "小于 5% 的变化应忽略，避免频繁修改编码器"
        );
        abr.observe_gcc(now + Duration::from_millis(600), 1_800_000);
        let update = abr.tick(now + Duration::from_millis(600)).unwrap();
        assert_eq!(update.bitrate_bps, 1_800_000);
    }

    #[test]
    fn falls_back_to_rr_loss_then_recovers_after_cooldown() {
        let now = Instant::now();
        let mut abr = AdaptiveBitrate::new(2_000_000);

        // 低于高丢包阈值不调整。
        abr.observe_receiver_report(now, 0.05);
        assert!(abr.tick(now).is_none());

        // 严重丢包降 30%。
        abr.observe_receiver_report(now + Duration::from_millis(100), 0.25);
        let update = abr.tick(now + Duration::from_millis(100)).unwrap();
        assert_eq!(update.bitrate_bps, 1_400_000);
        assert_eq!(update.reason, "rr-loss");

        // 冷却期内不恢复。
        abr.observe_receiver_report(now + Duration::from_millis(700), 0.0);
        assert!(abr.tick(now + Duration::from_millis(700)).is_none());

        // 2 秒后链路健康，逐步恢复（每次约 10%）。
        let later = now + Duration::from_millis(100) + RECOVER_COOLDOWN;
        abr.observe_receiver_report(later, 0.0);
        let update = abr.tick(later).expect("应开始恢复码率");
        assert_eq!(update.reason, "recover");
        assert_eq!(update.bitrate_bps, 1_540_000);
    }

    #[test]
    fn send_queue_block_reduces_rate() {
        let now = Instant::now();
        let mut abr = AdaptiveBitrate::new(2_000_000);
        // 未超过阈值不触发。
        abr.observe_send_time(now, Duration::from_millis(80), Duration::from_millis(100));
        assert!(abr.tick(now).is_none());

        abr.observe_send_time(
            now + Duration::from_millis(10),
            Duration::from_millis(400),
            Duration::from_millis(100),
        );
        let update = abr.tick(now + Duration::from_millis(10)).unwrap();
        assert_eq!(update.bitrate_bps, 1_700_000);
        assert_eq!(update.reason, "send-queue");
    }

    #[test]
    fn stale_gcc_falls_back_to_receiver_report() {
        let now = Instant::now();
        let mut abr = AdaptiveBitrate::new(2_000_000);
        abr.observe_gcc(now, 1_000_000);
        assert_eq!(abr.tick(now).unwrap().bitrate_bps, 1_000_000);

        // 5 秒后 GCC 未再更新（过期），改用 RR 丢包回退。
        let later = now + Duration::from_secs(5);
        abr.observe_receiver_report(later, 0.25);
        let update = abr.tick(later).expect("GCC 过期后应按 RR 调整");
        assert_eq!(update.reason, "rr-loss");
        assert_eq!(update.bitrate_bps, 700_000);
    }
}
