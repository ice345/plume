//! 聲音（M5-01）：預設關閉，打開後只有三種，以 A = 440 即時合成（原型 v0.3 的參數）：
//! - 輕叩：有請求等你；
//! - 對焦：打開聲音時試聽；
//! - 合上：交接做完，兩個音從相差半音滑到同度，像兩條線重合；每個交接最多一次。
//!
//! 每 10 秒最多兩聲（試聽不算）。合成成 WAV 放在快取資料夾，macOS 用 `afplay` 播放
//! （不阻塞介面；其他平台目前不出聲）。
#![cfg_attr(not(unix), allow(dead_code))]

use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sound {
    Tap,
    Focus,
    Chime,
}

impl Sound {
    #[cfg(test)]
    const ALL: [Sound; 3] = [Sound::Tap, Sound::Focus, Sound::Chime];

    fn name(self) -> &'static str {
        match self {
            Sound::Tap => "tap",
            Sound::Focus => "focus",
            Sound::Chime => "chime",
        }
    }

    /// 每個分音：頻率、開始（秒）、長度（秒）、音量、從哪個頻率滑過來。
    fn partials(self) -> &'static [(f32, f32, f32, f32, Option<f32>)] {
        match self {
            Sound::Tap => &[
                (880.0, 0.0, 0.07, 0.05, None),
                (440.0, 0.0, 0.11, 0.035, None),
            ],
            Sound::Focus => &[(440.0, 0.0, 0.18, 0.03, None)],
            // 831 Hz 是 880 Hz 低半音；0.45 秒滑到同度。
            Sound::Chime => &[
                (880.0, 0.0, 1.2, 0.04, Some(831.0)),
                (880.0, 0.0, 1.2, 0.04, None),
            ],
        }
    }
}

pub const RATE: u32 = 44_100;
const FLOOR: f32 = 0.0001;
const ATTACK: f32 = 0.012;
const GLIDE: f32 = 0.45;

/// 指數漸變（Web Audio 的 exponentialRampToValueAtTime）。
fn ramp(from: f32, to: f32, t: f32, len: f32) -> f32 {
    from * (to / from).powf((t / len).clamp(0.0, 1.0))
}

/// 合成成取樣（單聲道，-1..1）。
pub fn samples(sound: Sound) -> Vec<f32> {
    let parts = sound.partials();
    let end = parts
        .iter()
        .map(|(_, s, d, ..)| s + d + 0.05)
        .fold(0.0, f32::max);
    let n = (end * RATE as f32) as usize;
    let mut out = vec![0.0f32; n];
    for &(f, start, dur, gain, from) in parts {
        let mut phase = 0.0f32;
        for (i, o) in out.iter_mut().enumerate() {
            let t = i as f32 / RATE as f32 - start;
            if !(0.0..=dur + 0.05).contains(&t) {
                continue;
            }
            let freq = match from {
                Some(f0) => ramp(f0, f, t, GLIDE),
                None => f,
            };
            let amp = if t < ATTACK {
                ramp(FLOOR, gain, t, ATTACK)
            } else {
                ramp(gain, FLOOR, t - ATTACK, dur - ATTACK)
            };
            *o += amp * phase.sin();
            phase = (phase + std::f32::consts::TAU * freq / RATE as f32) % std::f32::consts::TAU;
        }
    }
    out
}

/// 16 位元 PCM 的 WAV。
pub fn wav(samples: &[f32]) -> Vec<u8> {
    let data = (samples.len() * 2) as u32;
    let mut b = Vec::with_capacity(44 + data as usize);
    b.extend_from_slice(b"RIFF");
    b.extend_from_slice(&(36 + data).to_le_bytes());
    b.extend_from_slice(b"WAVEfmt ");
    b.extend_from_slice(&16u32.to_le_bytes());
    b.extend_from_slice(&1u16.to_le_bytes()); // PCM
    b.extend_from_slice(&1u16.to_le_bytes()); // 單聲道
    b.extend_from_slice(&RATE.to_le_bytes());
    b.extend_from_slice(&(RATE * 2).to_le_bytes());
    b.extend_from_slice(&2u16.to_le_bytes());
    b.extend_from_slice(&16u16.to_le_bytes());
    b.extend_from_slice(b"data");
    b.extend_from_slice(&data.to_le_bytes());
    for s in samples {
        b.extend_from_slice(&((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16).to_le_bytes());
    }
    b
}

/// 聲音檔的位置（第一次用時寫入）。
fn file(sound: Sound) -> Option<PathBuf> {
    let dir = dirs::cache_dir()?.join("Plume").join("sounds");
    let path = dir.join(format!("{}-v1.wav", sound.name()));
    if !path.exists() {
        std::fs::create_dir_all(&dir).ok()?;
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, wav(&samples(sound))).ok()?;
        std::fs::rename(&tmp, &path).ok()?;
    }
    Some(path)
}

/// 播放（不等它播完）。
pub fn play(sound: Sound) {
    if std::env::var_os("PLUME_SOUND").is_some_and(|v| v == "log") {
        log::info!("聲音：{}", sound.name());
        return;
    }
    #[cfg(target_os = "macos")]
    std::thread::spawn(move || {
        let Some(path) = file(sound) else {
            return;
        };
        match std::process::Command::new("/usr/bin/afplay")
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            Ok(s) if s.success() => {}
            other => log::warn!("播不出聲音 {}：{other:?}", path.display()),
        }
    });
    #[cfg(not(target_os = "macos"))]
    let _ = file;
}

/// 什麼時候出聲：開關、每 10 秒最多兩聲、每個交接最多合上一次。
#[derive(Default)]
pub struct Sounds {
    pub on: bool,
    played: VecDeque<Instant>,
    chimed: HashSet<u64>,
}

const WINDOW: Duration = Duration::from_secs(10);
const PER_WINDOW: usize = 2;

impl Sounds {
    /// 要不要出聲（會記下這一聲）。
    fn allow(&mut self, now: Instant) -> bool {
        if !self.on {
            return false;
        }
        while self
            .played
            .front()
            .is_some_and(|t| now.duration_since(*t) >= WINDOW)
        {
            self.played.pop_front();
        }
        if self.played.len() >= PER_WINDOW {
            return false;
        }
        self.played.push_back(now);
        true
    }

    /// 有請求等你。
    pub fn tap(&mut self, now: Instant) -> bool {
        let ok = self.allow(now);
        if ok {
            play(Sound::Tap);
        }
        ok
    }

    /// 交接做完（同一個交接只響一次；第一次看到時就已經做完的不響）。
    pub fn chime(&mut self, handoff: u64, now: Instant) -> bool {
        if !self.chimed.insert(handoff) {
            return false;
        }
        let ok = self.allow(now);
        if ok {
            play(Sound::Chime);
        }
        ok
    }

    /// 已經做完的交接：之後不再為它合上。
    pub fn seen_done(&mut self, handoff: u64) {
        self.chimed.insert(handoff);
    }
}

/// 試聽（打開聲音時；不受限制）。
pub fn preview() {
    play(Sound::Focus);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一段取樣裡的頻率（數過零點）。
    fn freq(s: &[f32]) -> f32 {
        let crossings = s.windows(2).filter(|w| w[0] <= 0.0 && w[1] > 0.0).count();
        crossings as f32 * RATE as f32 / s.len() as f32
    }

    #[test]
    fn synthesizes_the_three_sounds() {
        let at = |t: f32| (t * RATE as f32) as usize;
        let tap = samples(Sound::Tap);
        assert_eq!(tap.len(), at(0.16));
        let peak = tap.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak > 0.05 && peak < 0.09, "{peak}");
        let focus = samples(Sound::Focus);
        assert!((freq(&focus[at(0.0)..at(0.1)]) - 440.0).abs() < 15.0);
        // 合上：一開始兩個音相差半音（拍頻），0.45 秒後同度。
        let chime = samples(Sound::Chime);
        assert_eq!(chime.len(), at(1.25));
        assert!((freq(&chime[at(0.6)..at(0.9)]) - 880.0).abs() < 10.0);
        // 尾巴淡到幾乎無聲。
        assert!(chime[at(1.2)..].iter().all(|v| v.abs() < 0.001));
        let dir = std::env::temp_dir().join(format!("plume-sound-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for s in Sound::ALL {
            let w = wav(&samples(s));
            assert_eq!(&w[..4], b"RIFF");
            assert_eq!(w.len(), 44 + samples(s).len() * 2);
            // macOS 讀得懂（afinfo 只讀檔，不出聲）。
            #[cfg(target_os = "macos")]
            {
                let path = dir.join(format!("{}.wav", s.name()));
                std::fs::write(&path, &w).unwrap();
                let out = std::process::Command::new("/usr/bin/afinfo")
                    .arg(&path)
                    .output()
                    .unwrap();
                let text = String::from_utf8_lossy(&out.stdout);
                assert!(out.status.success(), "{text}");
                assert!(text.contains("44100 Hz") && text.contains("1 ch"), "{text}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn at_most_two_in_ten_seconds_and_one_chime_per_handoff() {
        // 只看判斷，不真的播放。
        let mut s = Sounds::default();
        let t0 = Instant::now();
        assert!(!s.allow(t0), "關著不響");
        s.on = true;
        assert!(s.allow(t0));
        assert!(s.allow(t0 + Duration::from_secs(1)));
        assert!(!s.allow(t0 + Duration::from_secs(2)));
        assert!(s.allow(t0 + Duration::from_secs(10)));
        s.seen_done(7);
        assert!(!s.chimed.insert(7));
        assert!(s.chimed.insert(8));
    }
}
