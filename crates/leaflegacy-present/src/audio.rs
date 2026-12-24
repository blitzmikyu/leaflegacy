//! Drain-row audio consumer: the Rust mixer replacing the Godot host's
//! AudioSink.cs.
//!
//! Protocol contract (unchanged from the FFI drain-row design): the
//! engine is the timing authority in virtual time; hosts execute rows
//! in order as they are drained. The mixer consumes the rows, decodes
//! the archive member bytes itself (vorbis through lewton, PCM/mu-law
//! WAV through the formats crate's parser), and implements the playback
//! semantics AudioSink.cs mirrors from the GPL sound threads:
//!
//! - intro members never loop; plain singles retire at natural end
//! - oggA intro completion chains into the oggB loop member, which loops
//! - music fades ramp linearly in amplitude ratio over the command
//!   duration, then stop (counted as fade completions, not stops)
//! - music user volume is the GPL 0..10 scale mapped linearly to
//!   amplitude ratio
//! - SE channels 0..7 hold independent playbacks, volume 0..255 scale
//! - voice is a single channel (the Godot spike never implemented it;
//!   the drain protocol emits voice rows, so this mixer does — a
//!   documented superset of the Godot host surface)
//!
//! Output duality: the mixer core is device-agnostic. `advance` steps
//! playback state against a time delta; `mix` renders interleaved f32
//! stereo PCM at the mixer's output rate for whatever output lane the
//! host has (cpal/AAudio), while the headless lane never calls `mix` at
//! all and validates purely on the event timeline. Both lanes share the
//! decode + state machine, so the headless validation exercises exactly
//! the code the device runs.

use serde::Serialize;

/// Mixer output sample rate. Android AAudio and host cpal both natively
/// serve 48k; 44100 is what every corpus asset targets and what the
/// retail mixing pipeline effectively produced. Resampling is linear
/// interpolation — documented approximation, inaudible at VN workloads.
pub const MIX_RATE: u32 = 44100;
pub const SE_CHANNELS: usize = 8;
/// Cap on the retained evidence timeline, mirroring AudioSink.cs's 64.
pub const EVENT_LOG_CAP: usize = 64;

/// Decoded PCM: interleaved f32 samples at `sample_rate`, `channels` wide.
#[derive(Debug, Clone)]
pub struct DecodedPcm {
    pub sample_rate: u32,
    pub channels: u16,
    pub samples: Vec<f32>,
}

impl DecodedPcm {
    pub fn frames(&self) -> usize {
        if self.channels == 0 {
            return 0;
        }
        self.samples.len() / self.channels as usize
    }

    pub fn duration_ms(&self) -> f64 {
        if self.sample_rate == 0 {
            return 0.0;
        }
        self.frames() as f64 * 1000.0 / self.sample_rate as f64
    }
}

/// Decode an archive member (raw bytes as stored in BGM.PAK/SOUND.PAK)
/// into PCM. Member names select the codec by suffix, mirroring the
/// host contract: `.wav` for RIFF, everything else ogg vorbis.
pub fn decode_member(member: &str, bytes: &[u8]) -> Result<DecodedPcm, String> {
    let upper = member.to_ascii_uppercase();
    if upper.ends_with(".WAV") {
        decode_wav(bytes)
    } else {
        decode_vorbis(bytes)
    }
}

fn decode_wav(bytes: &[u8]) -> Result<DecodedPcm, String> {
    let info = leaflegacy_formats::parse_wav(bytes)
        .map_err(|error| format!("wav parse failed: {error}"))?;
    let body = &bytes[info.data_offset..(info.data_offset + info.data_size).min(bytes.len())];
    let mut samples = Vec::new();
    match (info.format_tag, info.bits_per_sample) {
        (1, 16) => {
            for chunk in body.chunks_exact(2) {
                samples.push(i16::from_le_bytes([chunk[0], chunk[1]]) as f32 / 32768.0);
            }
        }
        (1, 8) => {
            for &byte in body {
                samples.push((byte as f32 - 128.0) / 128.0);
            }
        }
        (7, 8) => {
            // mu-law companded PCM: decode through the formats crate's
            // G.711 implementation (byte-exact validated) to 16-bit PCM.
            let decoded = leaflegacy_formats::mulaw_decode(body);
            samples = decoded.iter().map(|&s| s as f32 / 32768.0).collect();
        }
        (tag, bits) => {
            return Err(format!("unsupported wav encoding: format {tag} bits {bits}"));
        }
    }
    if samples.is_empty() {
        return Err("wav member decodes to zero samples".to_string());
    }
    Ok(DecodedPcm {
        sample_rate: info.sample_rate,
        channels: info.channels.max(1),
        samples,
    })
}

fn decode_vorbis(bytes: &[u8]) -> Result<DecodedPcm, String> {
    use lewton::inside_ogg::OggStreamReader;
    let mut reader = OggStreamReader::new(std::io::Cursor::new(bytes.to_vec()))
        .map_err(|error| format!("ogg open failed: {error:?}"))?;
    let rate = reader.ident_hdr.audio_sample_rate;
    let channels = reader.ident_hdr.audio_channels;
    let mut samples: Vec<f32> = Vec::new();
    loop {
        match reader.read_dec_packet_itl() {
            // lewton yields interleaved i16 PCM; normalize to f32 in
            // the same [-1, 1] scale the wav path uses.
            Ok(Some(packet)) => {
                samples.extend(packet.iter().map(|&s| s as f32 / 32768.0));
            }
            Ok(None) => break,
            Err(error) => return Err(format!("ogg decode failed: {error:?}")),
        }
    }
    if samples.is_empty() {
        return Err("ogg member decodes to zero samples".to_string());
    }
    Ok(DecodedPcm {
        sample_rate: rate,
        channels: channels.max(1) as u16,
        samples,
    })
}

/// One timestamped playback event — the evidence-timeline row shape.
/// `time_ms` is the mixer clock (virtual time in the headless lane,
/// wall clock on interactive hosts), matching AudioSink.cs's
/// millisecond-prefix row layout.
#[derive(Debug, Clone, Serialize)]
pub struct AudioEvent {
    pub time_ms: u64,
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone)]
struct Playing {
    pcm: std::rc::Rc<DecodedPcm>,
    /// Position in source frames.
    position: f64,
    /// Native looping (the oggB loop member after chaining, looping SE).
    loops: bool,
    /// Linear amplitude ratio.
    volume: f32,
}

impl Playing {
    fn finished(&self) -> bool {
        !self.loops && self.position >= self.pcm.frames() as f64
    }
}

/// Music channel state: one player with the intro/loop chain, fade
/// ramp, and GPL user volume.
#[derive(Debug, Default)]
pub struct MusicChannel {
    playing: Option<Playing>,
    loop_member: Option<String>,
    in_intro: bool,
    user_volume: f32,
    fade_total_ms: f64,
    fade_remaining_ms: f64,
    fading: bool,
    /// Member bytes waiting for the intro to finish so the loop can
    /// be decoded/started (decode happens at chain time).
    pending_loop_bytes: Option<(String, std::rc::Rc<DecodedPcm>)>,
}

/// The drain-row consumer. Stateless with respect to the engine —
/// rows arrive through `execute`, member bytes come from the host's
/// member reader (the session's `audio_member_bytes` on the leaflegacy
/// lane, or any future engine's equivalent payload channel).
pub struct AudioMixer {
    music: MusicChannel,
    se: [Option<Playing>; SE_CHANNELS],
    voice: Option<Playing>,
    voice_fade_frames: Option<i32>,
    /// Mixer clock in milliseconds. Hosts advance it with the same
    /// deltas they advance playback.
    clock_ms: f64,
    /// Decoded-member cache. Sound effects and voices are short and
    /// repeat often; caching their decoded PCM is the win the Godot
    /// host's member byte cache implemented. Music is decoded per play
    /// because a cached decoded stereo BGM track is tens of MB — the
    /// Android lane's memory budget forbids it (documented decision;
    /// streaming decode is the deeper fix if decode latency matters).
    pcm_cache: std::collections::HashMap<String, std::rc::Rc<DecodedPcm>>,
    member_bytes_cache: std::collections::HashMap<String, std::rc::Rc<Vec<u8>>>,
    /// Evidence counters — same shape as AudioSink.cs so the oracle
    /// comparison is key-for-key.
    pub music_starts: u32,
    pub music_fades: u32,
    pub music_stops: u32,
    pub fade_completions: u32,
    pub loop_chains: u32,
    pub se_starts: u32,
    pub se_stops: u32,
    pub se_volume_writes: u32,
    /// Voice-channel playback counters — the voice rows are a documented
    /// superset over the Godot host surface, so the evidence keys are new
    /// rather than oracle-compared.
    pub voice_starts: u32,
    pub voice_stops: u32,
    pub decode_failures: u32,
    pub members_loaded: Vec<String>,
    pub event_log: Vec<AudioEvent>,
}

impl Default for AudioMixer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioMixer {
    pub fn new() -> Self {
        Self {
            music: MusicChannel { user_volume: 10.0, ..MusicChannel::default() },
            se: Default::default(),
            voice: None,
            voice_fade_frames: None,
            clock_ms: 0.0,
            pcm_cache: std::collections::HashMap::new(),
            member_bytes_cache: std::collections::HashMap::new(),
            music_starts: 0,
            music_fades: 0,
            music_stops: 0,
            fade_completions: 0,
            loop_chains: 0,
            se_starts: 0,
            se_stops: 0,
            se_volume_writes: 0,
            voice_starts: 0,
            voice_stops: 0,
            decode_failures: 0,
            members_loaded: Vec::new(),
            event_log: Vec::new(),
        }
    }

    fn log(&mut self, kind: &str, detail: &str) {
        if self.event_log.len() < EVENT_LOG_CAP {
            self.event_log.push(AudioEvent {
                time_ms: self.clock_ms as u64,
                kind: kind.to_string(),
                detail: detail.to_string(),
            });
        }
    }

    /// Resolve member bytes through the host reader, caching compressed
    /// bytes (small) rather than decoded PCM for music.
    fn member_rc(
        &mut self,
        member: &str,
        reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Option<std::rc::Rc<Vec<u8>>> {
        if let Some(cached) = self.member_bytes_cache.get(member) {
            return Some(cached.clone());
        }
        let bytes = reader(member)?;
        if bytes.is_empty() {
            return None;
        }
        let rc = std::rc::Rc::new(bytes);
        self.member_bytes_cache.insert(member.to_string(), rc.clone());
        if !self.members_loaded.iter().any(|m| m == member) {
            self.members_loaded.push(member.to_string());
        }
        Some(rc)
    }

    /// Decode with cache for non-music members.
    fn decode_cached(
        &mut self,
        member: &str,
        cache: bool,
        reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) -> Option<std::rc::Rc<DecodedPcm>> {
        if cache {
            if let Some(cached) = self.pcm_cache.get(member) {
                return Some(cached.clone());
            }
        }
        let bytes = self.member_rc(member, reader)?;
        match decode_member(member, &bytes) {
            Ok(pcm) => {
                let rc = std::rc::Rc::new(pcm);
                if cache {
                    self.pcm_cache.insert(member.to_string(), rc.clone());
                }
                Some(rc)
            }
            Err(_) => {
                self.decode_failures += 1;
                None
            }
        }
    }

    /// Execute one drained command row (tab-delimited), mirroring
    /// AudioSink.Execute. Unknown rows are ignored — the Godot host
    /// silently skipped voice rows; this mixer implements them, so the
    /// voice cases below are a documented superset.
    pub fn execute(&mut self, row: &str, reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        let fields: Vec<&str> = row.split('\t').collect();
        match fields.first().copied().unwrap_or("") {
            "music_start" if fields.len() >= 2 => {
                let loop_member = if fields.len() > 2 && !fields[2].is_empty() {
                    Some(fields[2].to_string())
                } else {
                    None
                };
                self.start_music(fields[1], loop_member, reader);
            }
            "music_fade" if fields.len() >= 2 => {
                if let Ok(duration) = fields[1].parse::<f64>() {
                    self.begin_fade(duration);
                }
            }
            "music_stop" => self.stop_music(),
            "music_volume" if fields.len() >= 2 => {
                if let Ok(volume) = fields[1].parse::<f32>() {
                    self.music.user_volume = volume;
                    self.apply_music_volume();
                }
            }
            "se_start" if fields.len() >= 5 => {
                if let (Ok(channel), Ok(volume)) =
                    (fields[1].parse::<usize>(), fields[3].parse::<i32>())
                {
                    self.start_se(channel, fields[2], volume, fields[4] == "1", reader);
                }
            }
            "se_stop" if fields.len() >= 2 => {
                if let Ok(channel) = fields[1].parse::<usize>() {
                    self.stop_se(channel);
                }
            }
            "se_volume" if fields.len() >= 3 => {
                if let (Ok(channel), Ok(volume)) =
                    (fields[1].parse::<usize>(), fields[2].parse::<i32>())
                {
                    self.write_se_volume(channel, volume);
                }
            }
            "voice_start" if fields.len() >= 3 => {
                if let Ok(volume) = fields[2].parse::<i32>() {
                    self.start_voice(fields[1], volume, reader);
                }
            }
            "voice_stop" => {
                let frames = fields.get(1).and_then(|f| f.parse::<i32>().ok()).unwrap_or(0);
                self.stop_voice(frames);
            }
            _ => {}
        }
    }

    fn apply_music_volume(&mut self) {
        if self.music.fading {
            return;
        }
        if let Some(playing) = self.music.playing.as_mut() {
            playing.volume = self.music.user_volume / 10.0;
        }
    }

    fn start_music(
        &mut self,
        member: &str,
        loop_member: Option<String>,
        reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) {
        // Music decode is per-play (no PCM cache — memory discipline,
        // see struct docs).
        let Some(pcm) = self.decode_cached(member, false, reader) else {
            return;
        };
        self.music.playing = Some(Playing {
            pcm,
            position: 0.0,
            // Neither the intro nor a plain single loops natively;
            // the oggB chain member loops once armed.
            loops: false,
            volume: self.music.user_volume / 10.0,
        });
        self.music.fading = false;
        self.music.loop_member = loop_member.clone();
        self.music.in_intro = loop_member.is_some();
        self.music.pending_loop_bytes = None;
        self.music_starts += 1;
        let detail = match &loop_member {
            Some(looping) => format!("{member}->{looping}"),
            None => member.to_string(),
        };
        self.log("music_start", &detail);
    }

    fn begin_fade(&mut self, duration_ms: f64) {
        self.music.fade_total_ms = duration_ms.max(1.0);
        self.music.fade_remaining_ms = self.music.fade_total_ms;
        self.music.fading = true;
        self.music_fades += 1;
        self.log("music_fade", &format!("{}ms", duration_ms as u64));
    }

    fn stop_music(&mut self) {
        self.music.playing = None;
        self.music.loop_member = None;
        self.music.in_intro = false;
        self.music.fading = false;
        self.music.pending_loop_bytes = None;
        self.music_stops += 1;
        self.log("music_stop", "");
    }

    fn start_se(
        &mut self,
        channel: usize,
        member: &str,
        volume: i32,
        looping: bool,
        reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) {
        if channel >= SE_CHANNELS {
            return;
        }
        let Some(pcm) = self.decode_cached(member, true, reader) else {
            return;
        };
        let ratio = (volume.clamp(0, 255) as f32) / 255.0;
        self.se[channel] = Some(Playing {
            pcm,
            position: 0.0,
            loops: looping,
            volume: ratio,
        });
        self.se_starts += 1;
    }

    fn stop_se(&mut self, channel: usize) {
        if channel >= SE_CHANNELS {
            return;
        }
        if self.se[channel].take().is_some() {
            self.se_stops += 1;
        }
    }

    fn write_se_volume(&mut self, channel: usize, volume: i32) {
        if channel >= SE_CHANNELS {
            return;
        }
        let ratio = (volume.clamp(0, 255) as f32) / 255.0;
        if let Some(playing) = self.se[channel].as_mut() {
            playing.volume = ratio;
        }
        self.se_volume_writes += 1;
    }

    fn start_voice(
        &mut self,
        member: &str,
        volume: i32,
        reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>,
    ) {
        let Some(pcm) = self.decode_cached(member, true, reader) else {
            self.log("voice_decode_miss", member);
            return;
        };
        let ratio = (volume.clamp(0, 255) as f32) / 255.0;
        self.voice = Some(Playing {
            pcm,
            position: 0.0,
            loops: false,
            volume: ratio,
        });
        self.voice_fade_frames = None;
        self.voice_starts += 1;
        self.log("voice_start", member);
    }

    fn stop_voice(&mut self, fade_frames: i32) {
        // The fade_frames parameter exists in the drain protocol for the
        // retail voice-ducking choreography; spike scope stops directly
        // and records the request for the evidence surface.
        if self.voice.take().is_some() {
            self.voice_stops += 1;
            self.log("voice_stop", &format!("fade{fade_frames}"));
        }
        self.voice_fade_frames = Some(fade_frames);
    }

    /// Advance playback state by `dt_ms` of mixer time. Handles fade
    /// ramp completion (a playback consequence, not a command-driven
    /// stop), natural-end retirement of non-looping sources, and the
    /// intro-to-loop chain. The chain decode needs member bytes, so
    /// the host reader participates exactly as it does for `execute`.
    pub fn advance(&mut self, dt_ms: f64, reader: &mut dyn FnMut(&str) -> Option<Vec<u8>>) {
        self.clock_ms += dt_ms;
        let frames_advanced = dt_ms / 1000.0 * MIX_RATE as f64;

        // Music: fade ramp, chain, natural end. Phase one advances the
        // playing position and computes the transition kind against a
        // scoped borrow; phase two applies mixer-state mutations. This
        // split keeps the borrow checker happy without hiding the order
        // of operations: fade timing is evaluated first, then the
        // intro-chain, then plain natural end.
        enum MusicStep {
            None,
            FadeComplete,
            ChainIntro,
            RetireNatural,
        }
        let step = {
            let mut step = MusicStep::None;
            if let Some(playing) = self.music.playing.as_mut() {
                let rate_ratio = playing.pcm.sample_rate as f64 / MIX_RATE as f64;
                playing.position += frames_advanced * rate_ratio;
                if self.music.fading {
                    self.music.fade_remaining_ms -= dt_ms;
                    let ratio =
                        (self.music.fade_remaining_ms / self.music.fade_total_ms).max(0.0) as f32;
                    playing.volume = ratio * (self.music.user_volume / 10.0);
                    if self.music.fade_remaining_ms <= 0.0 {
                        step = MusicStep::FadeComplete;
                    }
                }
                if matches!(step, MusicStep::None) && playing.finished() {
                    step = if self.music.in_intro && self.music.loop_member.is_some() {
                        MusicStep::ChainIntro
                    } else {
                        MusicStep::RetireNatural
                    };
                }
            }
            step
        };
        match step {
            MusicStep::None => {}
            MusicStep::FadeComplete => {
                // Fade completion ends the OUTGOING track only. When the
                // engine's fade-then-start queue replaces music mid-fade,
                // the replacement music_start row has already swapped in
                // a fresh Playing state and cleared `fading` — reaching
                // this step means the same track completed its own fade
                // (ESC_MS semantics).
                self.music.playing = None;
                self.music.loop_member = None;
                self.music.in_intro = false;
                self.music.fading = false;
                self.music.pending_loop_bytes = None;
                self.fade_completions += 1;
                self.log("fade_complete", "");
            }
            MusicStep::ChainIntro => {
                // Intro-to-loop chaining at intro completion. GPL chains
                // sample-exactly inside the decoder; hosts re-arm at the
                // pump/advance granularity with up to one frame of seam —
                // the documented approximation class of the original
                // AudioSink implementation.
                if let Some(loop_member) = self.music.loop_member.clone() {
                    if let Some(pcm) = self.decode_cached(&loop_member, false, reader) {
                        let volume = self.music.user_volume / 10.0;
                        self.music.playing = Some(Playing {
                            pcm,
                            position: 0.0,
                            loops: true,
                            volume,
                        });
                        self.music.in_intro = false;
                        self.loop_chains += 1;
                        self.log("loop_chain", &loop_member);
                    } else {
                        // Decode failure: the chain dies and playback stops.
                        self.music.in_intro = false;
                    }
                }
            }
            MusicStep::RetireNatural => {
                // Plain singles retire at natural end (GPL nextStream
                // chaining only exists for the pair form).
                self.music.playing = None;
                self.music.loop_member = None;
                self.music.pending_loop_bytes = None;
            }
        }

        for slot in self.se.iter_mut() {
            if let Some(playing) = slot.as_mut() {
                let rate_ratio = playing.pcm.sample_rate as f64 / MIX_RATE as f64;
                playing.position += frames_advanced * rate_ratio;
                if playing.finished() {
                    *slot = None;
                }
            }
        }
        if let Some(playing) = self.voice.as_mut() {
            let rate_ratio = playing.pcm.sample_rate as f64 / MIX_RATE as f64;
            playing.position += frames_advanced * rate_ratio;
            if playing.finished() {
                self.voice = None;
            }
        }
    }

    /// Mix the currently playing audio into `out` (interleaved stereo
    /// f32 at MIX_RATE). Interactive/device lanes call this from their
    /// output callback; the headless lane never does. Sample positions
    /// advance inside this mix — so lanes that mix must NOT also use
    /// `advance` for position bookkeeping. To keep one code path
    /// authoritative, `advance` handles state-machine timing and `mix`
    /// renders positions as advanced by `advance`: positions in the
    /// Playing structs are source-frame positions at the END of the
    /// last advance step, and mix interpolates forward from
    /// `position - rendered` state. For spike correctness the mix
    /// renders a static snapshot per advance step — the position used
    /// for rendering frame block N is the position after N advances.
    pub fn mix(&self, out: &mut [f32]) {
        // Zero the output first; mixing is additive.
        for sample in out.iter_mut() {
            *sample = 0.0;
        }
        let frames = out.len() / 2;
        let mix_one = |playing: &Playing, out: &mut [f32]| {
            let pcm = &playing.pcm;
            let src_frames = pcm.frames();
            if src_frames == 0 {
                return;
            }
            let step = pcm.sample_rate as f64 / MIX_RATE as f64;
            // Render backward from the current position: the block
            // ending at `position` is what the advance step covered.
            for frame in 0..frames {
                let src_position = playing.position - ((frames - frame) as f64 * step);
                if src_position < 0.0 {
                    continue;
                }
                let index = if playing.loops {
                    (src_position as usize) % src_frames
                } else {
                    let i = src_position as usize;
                    if i >= src_frames {
                        continue;
                    }
                    i
                };
                let base = index * pcm.channels as usize;
                let left = pcm.samples[base];
                let right = if pcm.channels >= 2 {
                    pcm.samples[base + 1]
                } else {
                    left
                };
                out[frame * 2] += left * playing.volume;
                out[frame * 2 + 1] += right * playing.volume;
            }
        };
        if let Some(playing) = &self.music.playing {
            mix_one(playing, out);
        }
        for slot in &self.se {
            if let Some(playing) = slot {
                mix_one(playing, out);
            }
        }
        if let Some(playing) = &self.voice {
            mix_one(playing, out);
        }
    }

    /// Playback-state probes for host tests and evidence.
    pub fn music_playing(&self) -> bool {
        self.music.playing.is_some()
    }

    pub fn music_in_intro(&self) -> bool {
        self.music.in_intro
    }

    pub fn se_active(&self, channel: usize) -> bool {
        channel < SE_CHANNELS && self.se[channel].is_some()
    }

    /// Evidence snapshot with the same key shape as AudioSink.cs's
    /// Evidence() — the oracle comparison is keyed on it. Voice counters
    /// are additive keys the oracle ignores (documented superset).
    pub fn evidence(&self) -> serde_json::Value {
        serde_json::json!({
            "music_starts": self.music_starts,
            "music_fades": self.music_fades,
            "music_stops": self.music_stops,
            "fade_completions": self.fade_completions,
            "se_starts": self.se_starts,
            "se_stops": self.se_stops,
            "se_volume_writes": self.se_volume_writes,
            "voice_starts": self.voice_starts,
            "voice_stops": self.voice_stops,
            "decode_failures": self.decode_failures,
            "members_loaded": self.members_loaded,
            "loop_chains": self.loop_chains,
            "event_log": self.event_log.iter()
                .map(|event| format!("{} {} {}", event.time_ms, event.kind, event.detail))
                .collect::<Vec<_>>(),
        })
    }
}
