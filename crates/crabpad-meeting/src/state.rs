use crate::MeetingSession;

/* ---------- 状态机 ---------- */

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Draft,
    Idle,
    Recording,
    Paused,
    Stopping,
    Done,
    Cancelled,
}

impl Phase {
    pub fn as_str(self) -> &'static str {
        match self {
            Phase::Draft => "draft",
            Phase::Idle => "idle",
            Phase::Recording => "recording",
            Phase::Paused => "paused",
            Phase::Stopping => "stopping",
            Phase::Done => "done",
            Phase::Cancelled => "cancelled",
        }
    }

    /// 落盘/恢复解析（未知值回 Idle，调用方视为无会话）
    pub fn from_str(s: &str) -> Phase {
        match s {
            "draft" => Phase::Draft,
            "recording" => Phase::Recording,
            "paused" => Phase::Paused,
            "stopping" => Phase::Stopping,
            "done" => Phase::Done,
            "cancelled" => Phase::Cancelled,
            _ => Phase::Idle,
        }
    }

    pub fn is_active(self) -> bool {
        matches!(self, Phase::Recording | Phase::Paused | Phase::Stopping)
    }
}

/// 状态机输入事件（桥命令的宿主侧抽象）
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetingEv {
    Start,
    Pause,
    Resume,
    Stop,
    /// Stopping → Done（老架构 M1 由 Stop 链立即续发；本构建同理）
    Finish,
    Cancel,
}

/// 状态机输出（宿主据此回包/推事件）
#[derive(Clone, Debug, PartialEq)]
pub enum MeetingOut {
    Error(String),
    StateChanged(Phase),
}

fn ev_name(ev: MeetingEv) -> &'static str {
    match ev {
        MeetingEv::Start => "start",
        MeetingEv::Pause => "pause",
        MeetingEv::Resume => "resume",
        MeetingEv::Stop => "stop",
        MeetingEv::Finish => "finish",
        MeetingEv::Cancel => "cancel",
    }
}

/// 状态机转移（纯函数）：合法转移改写会话并回 StateChanged，否则 Error（会话不动）
pub fn advance(s: &mut MeetingSession, ev: MeetingEv, now_unix: i64) -> MeetingOut {
    match (ev, s.phase) {
        (MeetingEv::Start, Phase::Idle) | (MeetingEv::Start, Phase::Draft) => {
            s.started_unix = now_unix;
            s.phase = Phase::Recording;
            MeetingOut::StateChanged(Phase::Recording)
        }
        (MeetingEv::Pause, Phase::Recording) => {
            s.paused_at_unix = Some(now_unix);
            s.phase = Phase::Paused;
            MeetingOut::StateChanged(Phase::Paused)
        }
        (MeetingEv::Resume, Phase::Paused) => {
            if let Some(at) = s.paused_at_unix.take() {
                s.paused_total_secs += (now_unix - at).max(0);
            }
            s.phase = Phase::Recording;
            MeetingOut::StateChanged(Phase::Recording)
        }
        (MeetingEv::Stop, Phase::Recording) | (MeetingEv::Stop, Phase::Paused) => {
            if let Some(at) = s.paused_at_unix.take() {
                s.paused_total_secs += (now_unix - at).max(0);
            }
            s.phase = Phase::Stopping;
            MeetingOut::StateChanged(Phase::Stopping)
        }
        (MeetingEv::Finish, Phase::Stopping) => {
            s.ended_unix = Some(now_unix);
            s.phase = Phase::Done;
            MeetingOut::StateChanged(Phase::Done)
        }
        (MeetingEv::Cancel, p) if p.is_active() => {
            if let Some(at) = s.paused_at_unix.take() {
                s.paused_total_secs += (now_unix - at).max(0);
            }
            s.ended_unix = Some(now_unix);
            s.phase = Phase::Cancelled;
            MeetingOut::StateChanged(Phase::Cancelled)
        }
        (ev, p) => MeetingOut::Error(format!("状态机拒绝 {} 于 {} 阶段", ev_name(ev), p.as_str())),
    }
}
