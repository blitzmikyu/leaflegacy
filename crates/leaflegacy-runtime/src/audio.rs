//! GPL soundDS/ESC_M-family audio state machine. Script-visible audio
//! semantics — which music track is playing, intro/loop pairing, crossfade
//! queuing, fade-out deadlines, SE channel occupancy — all of which are
//! execution-relevant because ESC_MW and ESC_SEW gate the interpreter on
//! playback state. Reversed from the Routes-generation GPL mirror
//! (soundDS.h/cpp, Escript.cpp EOprM/MS/MW/SE/SEP/SES/SEV/SEW); no GPL
//! code is copied.
//!
//! Timing: fade-out ramps count `frame` iterations of a 33ms thread step
//! (fo_fps=33), so fade deadlines are frame*33ms of virtual time. Music
//! changes always go through the fade-then-start queue (ESC_M passes
//! bFade=TRUE); there is no simultaneous crossfade mix — the replacement
//! track starts when the outgoing fade completes.


/// Virtual-millisecond fade step: GPL fo_exec Sleeps fo_fps=33ms per step.
pub const FADE_STEP_MS: f64 = 33.0;
/// GPL FadeOut default frame parameter.
pub const DEFAULT_FADE_FRAMES: i32 = 25;
/// SE channel count. GPL hEvtSndMax is 2 but the retail corpus indexes
/// channels 0..5 (ESC_SEP/SES param0), so the retail generation carries
/// more event-sound handles; 8 covers every observed channel.
pub const SE_CHANNEL_COUNT: usize = 8;

#[derive(Debug, Clone)]
pub struct MusicTrack {
    pub music_num: i32,
    /// Resolved archive member actually playing (BGM_003.ogg or the
    /// intro member of an oggA/oggB pair).
    pub member: String,
    /// Loop member when the pair exists; the intro plays once and the
    /// loop member repeats (GPL nextStream chaining at OGG_DEC_END).
    pub loop_member: Option<String>,
    /// Virtual-ms duration of the intro/member and the loop member.
    pub member_ms: f64,
    pub loop_ms: Option<f64>,
    pub started_ms: f64,
    /// While fading: the virtual-ms deadline at which the fade completes
    /// and the track stops. GPL arms fo_frame iterations of the 33ms
    /// fade thread.
    pub fadeout_until_ms: Option<f64>,
    /// Fade duration in effect for MW deadline math.
    pub fadeout_span_ms: f64,
}

impl MusicTrack {
    /// Playback position in virtual ms within the intro/loop structure.
    pub fn position_ms(&self, now_ms: f64) -> f64 {
        let elapsed = (now_ms - self.started_ms).max(0.0);
        if let (Some(loop_ms), Some(_)) = (self.loop_ms, &self.loop_member) {
            if elapsed <= self.member_ms {
                return elapsed;
            }
            if loop_ms > 0.0 {
                return self.member_ms + (elapsed - self.member_ms) % loop_ms;
            }
        }
        elapsed.min(self.member_ms)
    }

    /// True once a non-looping single-file track has played through.
    pub fn natural_end_reached(&self, now_ms: f64) -> bool {
        if self.loop_member.is_some() {
            return false;
        }
        now_ms - self.started_ms >= self.member_ms
    }
}

#[derive(Debug, Clone, Default)]
pub struct MusicChannel {
    pub playing: Option<MusicTrack>,
    /// Queued replacement armed by ESC_M while a track was playing:
    /// starts when the outgoing fade completes (GPL nextMusicNum chain).
    pub pending: Option<MusicTrack>,
    /// Volume state 0..10 user scale mirrored from config (script MV
    /// writes are tracked but host-facing only).
    pub volume: i32,
}

#[derive(Debug, Clone)]
pub struct SePlayback {
    pub se_num: i32,
    pub member: String,
    pub started_ms: f64,
    pub duration_ms: f64,
    pub looping: bool,
    pub volume: i32,
}

impl SePlayback {
    /// GPL PCM_PLAY test: non-looping effects end at start+duration;
    /// looping effects never end on their own.
    pub fn playing_at(&self, now_ms: f64) -> bool {
        if self.looping {
            return true;
        }
        now_ms < self.started_ms + self.duration_ms
    }
}

/// Host-facing playback command. The engine is the timing authority: it
/// emits these as virtual-time state transitions occur, and hosts execute
/// them against the wall clock on receipt. Since interactive hosts pump
/// the engine at their render frame rate, virtual and real time stay
/// within a frame of each other — the same relationship the GPL's
/// asynchronous fo_exec/sound threads had to the interpreter loop.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioCommand {
    /// Start the BGM member. When loop_member is present the intro
    /// member plays once and the loop member repeats seamlessly
    /// (GPL nextStream chaining at OGG_DEC_END).
    MusicStart {
        member: String,
        loop_member: Option<String>,
    },
    /// Fade the playing music to silence over the given milliseconds,
    /// then stop. GPL fo_exec ramps in frame iterations of 33ms.
    MusicFadeOut { duration_ms: u32 },
    /// Immediate music stop (ESC_MS with fade 0).
    MusicStop,
    /// Music volume write, GPL user scale 0..10 (ESC_MV).
    MusicVolume { volume: i32 },
    /// Start an SE member on a channel, replacing anything playing.
    SeStart {
        channel: u32,
        member: String,
        volume: i32,
        looping: bool,
    },
    /// Stop an SE channel (ESC_SES).
    SeStop { channel: u32 },
    /// SE channel volume write (ESC_SEV), 0..255 scale.
    SeVolume { channel: u32, volume: i32 },
    /// Kusari-generation voice playback (ESC_VV/VX). The voice channel is
    /// exclusive — a new start replaces anything playing — and resolves
    /// bytes from VOICE.PAK rather than the SE archive. Volume is the
    /// 0..255 scale of the opcode default (255).
    VoiceStart { member: String, volume: i32 },
    /// Voice stop (ESC_VS): fade_frames 0 is the hard stop, nonzero the
    /// fadeout duration in 1/60s frames (GPL FadeOut control).
    VoiceStop { fade_frames: i32 },
}

#[derive(Debug, Clone, Default)]
pub struct AudioState {
    pub music: MusicChannel,
    pub se: Vec<Option<SePlayback>>,
    /// Monotonic counter bumped on every audible-state mutation, for
    /// host dirty-checking.
    pub revision: u64,
    /// FIFO of host playback commands; drained by the host each frame.
    commands: std::collections::VecDeque<AudioCommand>,
}

impl AudioState {
    pub fn new() -> Self {
        Self {
            music: MusicChannel::default(),
            se: (0..SE_CHANNEL_COUNT).map(|_| None).collect(),
            revision: 0,
            commands: std::collections::VecDeque::new(),
        }
    }

    /// ESC_M: start or queue music. Same-track replay while playing is a
    /// no-op per GPL orgMusicNum check. Returns true when state changed.
    pub fn change_music(&mut self, track: MusicTrack, now_ms: f64) -> bool {
        // GPL queues the replacement whenever a track occupies the channel —
        // including mid-fadeout, where the replacement chains behind the
        // in-flight fade. Only a naturally-finished track counts as absent.
        let playing_active = self
            .music
            .playing
            .as_ref()
            .map(|t| !t.natural_end_reached(now_ms))
            .unwrap_or(false);
        if playing_active {
            let current = self.music.playing.as_mut().unwrap();
            if current.music_num == track.music_num && current.fadeout_until_ms.is_none() {
                return false;
            }
            // Queue the replacement and arm the default fade on the
            // outgoing track — ESC_M passes bFade=TRUE and FadeOut's
            // default frame parameter applies.
            if current.fadeout_until_ms.is_none() {
                let span = DEFAULT_FADE_FRAMES as f64 * FADE_STEP_MS;
                current.fadeout_until_ms = Some(now_ms + span);
                current.fadeout_span_ms = span;
                self.commands.push_back(AudioCommand::MusicFadeOut {
                    duration_ms: span as u32,
                });
            }
            self.music.pending = Some(track);
        } else {
            self.commands.push_back(AudioCommand::MusicStart {
                member: track.member.clone(),
                loop_member: track.loop_member.clone(),
            });
            self.music.playing = Some(track);
        }
        self.revision += 1;
        true
    }

    /// ESC_MS: fade out or hard-stop. GPL: fade>0 arms the ramp, otherwise
    /// immediate stop; musicNum resets either way.
    pub fn stop_music(&mut self, fade_frames: i32, now_ms: f64) {
        if fade_frames > 0 {
            if let Some(track) = self.music.playing.as_mut() {
                if track.fadeout_until_ms.is_none() {
                    let span = fade_frames as f64 * FADE_STEP_MS;
                    track.fadeout_until_ms = Some(now_ms + span);
                    track.fadeout_span_ms = span;
                    self.commands.push_back(AudioCommand::MusicFadeOut {
                        duration_ms: span as u32,
                    });
                    self.revision += 1;
                }
            }
        } else if self.music.playing.take().is_some() {
            self.music.pending = None;
            self.commands.push_back(AudioCommand::MusicStop);
            self.revision += 1;
        }
    }

    /// Per-pump completion pass: expired fades stop the outgoing track
    /// and start the queued replacement. Also retires single-file tracks
    /// that played through naturally.
    pub fn pump(&mut self, now_ms: f64) {
        let mut changed = false;
        if let Some(track) = &self.music.playing {
            let fade_done = track
                .fadeout_until_ms
                .map(|until| now_ms >= until)
                .unwrap_or(false);
            if fade_done || track.natural_end_reached(now_ms) {
                self.music.playing = None;
                changed = true;
            }
        }
        if self.music.playing.is_none() {
            if let Some(mut pending) = self.music.pending.take() {
                pending.started_ms = now_ms;
                self.commands.push_back(AudioCommand::MusicStart {
                    member: pending.member.clone(),
                    loop_member: pending.loop_member.clone(),
                });
                self.music.playing = Some(pending);
                changed = true;
            }
        }
        // Retire finished SE channels.
        for channel in &mut self.se {
            if let Some(playback) = channel {
                if !playback.playing_at(now_ms) {
                    *channel = None;
                    changed = true;
                }
            }
        }
        if changed {
            self.revision += 1;
        }
    }

    /// ESC_MW blocking test: true while a music fade is incomplete.
    pub fn music_fade_incomplete(&self, now_ms: f64) -> bool {
        self.music
            .playing
            .as_ref()
            .and_then(|t| t.fadeout_until_ms)
            .map(|until| now_ms < until)
            .unwrap_or(false)
    }

    /// Virtual-ms at which the current music fade completes, for pacing
    /// deadlines. None when no fade is in flight.
    pub fn music_fade_deadline(&self) -> Option<f64> {
        self.music.playing.as_ref().and_then(|t| t.fadeout_until_ms)
    }

    /// ESC_SE/SEP: start an effect on a channel, replacing whatever was
    /// there (GPL CreateEffect re-creates the buffer object).
    pub fn play_se(&mut self, channel: usize, playback: SePlayback) {
        if channel < self.se.len() {
            self.commands.push_back(AudioCommand::SeStart {
                channel: channel as u32,
                member: playback.member.clone(),
                volume: playback.volume,
                looping: playback.looping,
            });
            self.se[channel] = Some(playback);
            self.revision += 1;
        }
    }

    /// Kusari voice system (GPL soundDS voice channel): exclusive-channel
    /// voice start. Member naming is the GPL `%05d_%03d_%03d.ogg` triple;
    /// the host resolves bytes from VOICE.PAK.
    pub fn play_voice(&mut self, member: String, volume: i32) {
        self.commands.push_back(AudioCommand::VoiceStart {
            member,
            volume,
        });
        self.revision += 1;
    }

    /// GPL EOprVS voice stop/fadeout control.
    pub fn stop_voice(&mut self, fade_frames: i32) {
        self.commands.push_back(AudioCommand::VoiceStop { fade_frames });
        self.revision += 1;
    }

    /// ESC_SES: stop a channel.
    pub fn stop_se(&mut self, channel: usize) {
        if channel < self.se.len() && self.se[channel].take().is_some() {
            self.commands.push_back(AudioCommand::SeStop {
                channel: channel as u32,
            });
            self.revision += 1;
        }
    }

    /// ESC_SEW blocking test: true while the channel is playing.
    pub fn se_playing(&self, channel: usize, now_ms: f64) -> bool {
        self.se
            .get(channel)
            .and_then(|c| c.as_ref())
            .map(|p| p.playing_at(now_ms))
            .unwrap_or(false)
    }

    /// Virtual-ms at which a non-looping channel playback ends.
    pub fn se_end_deadline(&self, channel: usize) -> Option<f64> {
        self.se
            .get(channel)
            .and_then(|c| c.as_ref())
            .filter(|p| !p.looping)
            .map(|p| p.started_ms + p.duration_ms)
    }

    /// ESC_SEV volume write.
    pub fn set_se_volume(&mut self, channel: usize, volume: i32) {
        if let Some(Some(playback)) = self.se.get_mut(channel) {
            playback.volume = volume;
            self.commands.push_back(AudioCommand::SeVolume {
                channel: channel as u32,
                volume,
            });
            self.revision += 1;
        }
    }

    /// ESC_MV music volume write, GPL user scale 0..10.
    pub fn set_music_volume(&mut self, volume: i32) {
        if self.music.volume != volume {
            self.music.volume = volume;
            self.commands.push_back(AudioCommand::MusicVolume { volume });
            self.revision += 1;
        }
    }

    /// Drain pending host playback commands. Hosts call once per frame.
    pub fn drain_commands(&mut self) -> Vec<AudioCommand> {
        self.commands.drain(..).collect()
    }

    /// Non-destructive read of the pending command queue.
    pub fn commands_peek(&self) -> Vec<AudioCommand> {
        self.commands.iter().cloned().collect()
    }
}

/// PCM WAV duration probe: RIFF header parse, data-chunk bytes over
/// byte rate. Returns milliseconds.
pub fn wav_duration_ms(bytes: &[u8]) -> Option<f64> {
    if bytes.len() < 44 || &bytes[0..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
        return None;
    }
    let mut offset = 12usize;
    let mut byte_rate = 0u32;
    let mut data_len = 0u32;
    while offset + 8 <= bytes.len() {
        let chunk_id = &bytes[offset..offset + 4];
        let chunk_size = u32::from_le_bytes([
            bytes[offset + 4],
            bytes[offset + 5],
            bytes[offset + 6],
            bytes[offset + 7],
        ]) as usize;
        if chunk_id == b"fmt " && offset + 8 + chunk_size <= bytes.len() && chunk_size >= 16 {
            // fmt body: format(2) channels(2) sample_rate(4) byte_rate(4) —
            // byte_rate sits at body offset 8, i.e. 16 past the chunk header.
            byte_rate = u32::from_le_bytes([
                bytes[offset + 16],
                bytes[offset + 17],
                bytes[offset + 18],
                bytes[offset + 19],
            ]);
        }
        if chunk_id == b"data" {
            data_len = chunk_size.min(bytes.len() - offset - 8) as u32;
            break;
        }
        offset += 8 + chunk_size + (chunk_size & 1);
    }
    if byte_rate == 0 || data_len == 0 {
        return None;
    }
    Some(data_len as f64 * 1000.0 / byte_rate as f64)
}

/// Ogg Vorbis duration probe: reads the first page for the vorbis
/// sample rate and scans backwards for the final page's granule
/// position. Scans the last 64KB for the final
/// page boundary, which covers any real-world page size.
pub fn ogg_duration_ms(bytes: &[u8]) -> Option<f64> {
    if bytes.len() < 64 || &bytes[0..4] != b"OggS" {
        return None;
    }
    // Vorbis identification packet in the first page: after the 27-byte
    // page header + segment table, the packet starts with 0x01 "vorbis";
    // the sample rate sits at byte offset 12 of the id packet.
    let segment_count = bytes[26] as usize;
    let id_start = 27 + segment_count;
    if bytes.len() < id_start + 16 || &bytes[id_start..id_start + 7] != b"\x01vorbis" {
        return None;
    }
    let rate = u32::from_le_bytes([
        bytes[id_start + 12],
        bytes[id_start + 13],
        bytes[id_start + 14],
        bytes[id_start + 15],
    ]) as f64;
    if rate <= 0.0 {
        return None;
    }
    // Scan backwards for the last OggS capture pattern.
    let scan_start = bytes.len().saturating_sub(65536);
    let mut last_granule = None;
    let mut pos = scan_start;
    while pos + 27 <= bytes.len() {
        if &bytes[pos..pos + 4] == b"OggS" {
            let granule = u64::from_le_bytes([
                bytes[pos + 6],
                bytes[pos + 7],
                bytes[pos + 8],
                bytes[pos + 9],
                bytes[pos + 10],
                bytes[pos + 11],
                bytes[pos + 12],
                bytes[pos + 13],
            ]);
            last_granule = Some(granule);
        }
        pos += 1;
    }
    last_granule.map(|g| g as f64 * 1000.0 / rate)
}

/// Resolve the retail BGM member for a music number: plain `.ogg`
/// preferred, falling back to the `_a` intro of an oggA/oggB pair
/// (GPL ChangeMusic search order). Returns (member, loop_member).
pub fn resolve_bgm_members(
    member_exists: impl Fn(&str) -> bool,
    music_num: i32,
) -> Option<(String, Option<String>)> {
    let plain = format!("BGM_{:03}.ogg", music_num);
    if member_exists(&plain) {
        return Some((plain, None));
    }
    // Retail archives name the pair BGM_NNN.oggA/oggB; the GPL searches
    // BGM_NNN_a.ogg — both spellings are checked for robustness.
    for (a, b) in [
        (
            format!("BGM_{:03}.oggA", music_num),
            format!("BGM_{:03}.oggB", music_num),
        ),
        (
            format!("BGM_{:03}_a.ogg", music_num),
            format!("BGM_{:03}_b.ogg", music_num),
        ),
    ] {
        if member_exists(&a) {
            return Some((a, member_exists(&b).then_some(b)));
        }
    }
    None
}

/// SE archive member for an effect number.
pub fn se_member_name(se_num: i32) -> String {
    format!("SE_{:04}.wav", se_num)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(num: i32, duration_ms: f64) -> MusicTrack {
        MusicTrack {
            music_num: num,
            member: format!("BGM_{num:03}.ogg"),
            loop_member: None,
            member_ms: duration_ms,
            loop_ms: None,
            started_ms: 0.0,
            fadeout_until_ms: None,
            fadeout_span_ms: 0.0,
        }
    }

    #[test]
    fn same_track_replay_is_noop() {
        let mut audio = AudioState::new();
        assert!(audio.change_music(track(10, 1000.0), 0.0));
        assert!(!audio.change_music(track(10, 1000.0), 100.0));
    }

    #[test]
    fn music_change_queues_and_completes_after_fade() {
        let mut audio = AudioState::new();
        audio.change_music(track(10, 60_000.0), 0.0);
        audio.change_music(track(11, 60_000.0), 100.0);
        // Queued: outgoing fades over default 25*33 = 825ms.
        assert!(audio.music.pending.is_some());
        assert!(audio.music_fade_incomplete(100.0 + 824.0));
        assert!(!audio.music_fade_incomplete(100.0 + 825.0));
        audio.pump(100.0 + 826.0);
        assert!(audio.music.pending.is_none());
        let now = audio.music.playing.as_ref().unwrap();
        assert_eq!(now.music_num, 11);
        assert_eq!(now.started_ms, 926.0);
    }

    #[test]
    fn stop_music_hard_vs_fade() {
        let mut audio = AudioState::new();
        audio.change_music(track(10, 60_000.0), 0.0);
        audio.stop_music(0, 100.0);
        assert!(audio.music.playing.is_none());
        audio.change_music(track(10, 60_000.0), 200.0);
        audio.stop_music(25, 300.0);
        assert!(audio.music_fade_incomplete(300.0 + 824.0));
        audio.pump(300.0 + 826.0);
        assert!(audio.music.playing.is_none());
    }

    #[test]
    fn se_playback_end_and_loop() {
        let mut audio = AudioState::new();
        audio.play_se(
            0,
            SePlayback {
                se_num: 806,
                member: "SE_0806.wav".into(),
                started_ms: 0.0,
                duration_ms: 500.0,
                looping: false,
                volume: 255,
            },
        );
        assert!(audio.se_playing(0, 499.0));
        assert!(!audio.se_playing(0, 500.0));
        assert_eq!(audio.se_end_deadline(0), Some(500.0));
        audio.play_se(
            1,
            SePlayback {
                se_num: 201,
                member: "SE_0201.wav".into(),
                started_ms: 0.0,
                duration_ms: 300.0,
                looping: true,
                volume: 255,
            },
        );
        assert!(audio.se_playing(1, 999999.0));
        assert_eq!(audio.se_end_deadline(1), None);
    }

    #[test]
    fn wav_duration_probe() {
        // 1 second of mono 22050Hz 16-bit PCM: byte rate 44100.
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36u32 + 44100).to_le_bytes());
        wav.extend_from_slice(b"WAVE");
        wav.extend_from_slice(b"fmt ");
        wav.extend_from_slice(&16u32.to_le_bytes());
        wav.extend_from_slice(&1u16.to_le_bytes()); // pcm
        wav.extend_from_slice(&1u16.to_le_bytes()); // mono
        wav.extend_from_slice(&22050u32.to_le_bytes());
        wav.extend_from_slice(&44100u32.to_le_bytes()); // byte rate
        wav.extend_from_slice(&2u16.to_le_bytes());
        wav.extend_from_slice(&16u16.to_le_bytes());
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&44100u32.to_le_bytes());
        wav.extend_from_slice(&vec![0u8; 44100]);
        let ms = wav_duration_ms(&wav).unwrap();
        assert!((ms - 1000.0).abs() < 1.0);
    }

    #[test]
    fn music_position_wraps_in_loop() {
        let mut t = track(10, 1000.0);
        t.loop_member = Some("BGM_010.oggB".into());
        t.loop_ms = Some(2000.0);
        assert_eq!(t.position_ms(500.0), 500.0);
        assert_eq!(t.position_ms(1500.0), 1000.0 + 500.0);
        assert_eq!(t.position_ms(4500.0), 1000.0 + 1500.0);
        assert!(!t.natural_end_reached(99999.0));
    }
}
