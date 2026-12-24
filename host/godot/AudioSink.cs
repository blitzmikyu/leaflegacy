using Godot;
using System;
using System.Collections.Generic;
using System.IO;

/// <summary>
/// Host-side audio playback mirror for the leaf-legacy engine. The Rust
/// core is the timing authority: it emits a FIFO of playback commands
/// (ll_audio_drain rows) and this sink executes them against the wall
/// clock with exact retail asset bytes pulled through ll_audio_member_copy
/// — the same relationship the GPL's asynchronous sound threads had to
/// the interpreter loop.
///
/// Spike-scope approximations, documented:
/// - The intro-to-loop chain is re-armed at frame granularity when the
///   intro player reports finished, so a seam of up to one frame (~16ms)
///   plus player-start latency is possible. GPL chains inside the decoder
///   exactly; a deeper host would pre-decode or use AudioStreamInteractive.
/// - Fades ramp volume linearly in amplitude ratio per wall-clock frame,
///   matching the GPL logarithmic-dB shape closely enough for the spike.
/// </summary>
public partial class AudioSink : Node
{
	/// <summary>Delegate the host wires to ll_audio_member_copy.</summary>
	public Func<string, byte[]?>? MemberReader;

	// Music state.
	private AudioStreamPlayer? _musicPlayer;
	private string? _musicLoopMember;
	private bool _musicInIntro;
	private float _musicUserVolume = 10.0f; // GPL user scale 0..10
	private double _fadeTotalMs;
	private double _fadeRemainingMs;
	private bool _fading;

	// SE channels: GPL hEvtSndMax divergence — corpus indexes 0-5, carry 8.
	private readonly AudioStreamPlayer?[] _sePlayers = new AudioStreamPlayer[8];
	private readonly float[] _seVolumes = new float[8];

	private readonly Dictionary<string, byte[]> _memberCache = new();

	// Evidence counters. MusicStops counts command-driven stops only;
	// fade completions are playback consequences tracked separately.
	public int MusicStarts;
	public int MusicFades;
	public int MusicStops;
	public int FadeCompletions;
	public int LoopChains;
	/// <summary>First 64 playback events as wall-clock timestamped rows,
	/// so evidence reports show the execution timeline the host produced
	/// from the command stream (starts, chains, fades, completions).</summary>
	public readonly List<string> EventLog = new();
	private readonly System.Diagnostics.Stopwatch _clock = System.Diagnostics.Stopwatch.StartNew();

	private void LogEvent(string kind, string detail)
	{
		if (EventLog.Count < 64)
		{
			EventLog.Add(((long)_clock.Elapsed.TotalMilliseconds) + " " + kind + " " + detail);
		}
	}
	public int SeStarts;
	public int SeStops;
	public int SeVolumeWrites;
	public int DecodeFailures;
	public readonly List<string> MembersLoaded = new();

	public override void _Ready()
	{
		_musicPlayer = new AudioStreamPlayer { Bus = "Master" };
		AddChild(_musicPlayer);
		for (int i = 0; i < _sePlayers.Length; i++)
		{
			_seVolumes[i] = 1.0f;
		}
	}

	private byte[]? MemberBytes(string member)
	{
		if (_memberCache.TryGetValue(member, out byte[]? cached))
		{
			return cached;
		}
		if (MemberReader == null)
		{
			return null;
		}
		byte[]? bytes = MemberReader(member);
		if (bytes != null && bytes.Length > 0)
		{
			_memberCache[member] = bytes;
			if (!MembersLoaded.Contains(member))
			{
				MembersLoaded.Add(member);
			}
		}
		return bytes;
	}

	private static float VolumeDbForRatio(float ratio)
	{
		if (ratio <= 0.0001f)
		{
			return -80.0f;
		}
		return 20.0f * MathF.Log10(ratio);
	}

	private AudioStream? DecodeMember(string member)
	{
		byte[]? bytes = MemberBytes(member);
		if (bytes == null)
		{
			DecodeFailures++;
			return null;
		}
		string upper = member.ToUpperInvariant();
		if (upper.EndsWith(".WAV"))
		{
			return DecodeWav(bytes);
		}
		// OGG members: .ogg / .oggA / .oggB — load from the memory buffer.
		try
		{
			var stream = AudioStreamOggVorbis.LoadFromBuffer(bytes);
			return stream;
		}
		catch (Exception error)
		{
			GD.PrintErr($"ogg decode failed for {member}: {error.Message}");
			DecodeFailures++;
			return null;
		}
	}

	private static AudioStreamWav? DecodeWav(byte[] bytes)
	{
		// Minimal RIFF parse: fmt chunk body then the data chunk payload.
		if (bytes.Length < 44 || bytes[0] != 'R' || bytes[8] != 'W')
		{
			return null;
		}
		int offset = 12;
		ushort channels = 0;
		uint rate = 0;
		ushort bits = 0;
		byte[]? pcm = null;
		while (offset + 8 <= bytes.Length)
		{
			string id = System.Text.Encoding.ASCII.GetString(bytes, offset, 4);
			int size = BitConverter.ToInt32(bytes, offset + 4);
			if (id == "fmt " && size >= 16 && offset + 8 + size <= bytes.Length)
			{
				channels = BitConverter.ToUInt16(bytes, offset + 10);
				rate = BitConverter.ToUInt32(bytes, offset + 12);
				bits = BitConverter.ToUInt16(bytes, offset + 22);
			}
			if (id == "data")
			{
				int available = Math.Min(size, bytes.Length - offset - 8);
				pcm = new byte[available];
				Array.Copy(bytes, offset + 8, pcm, 0, available);
				break;
			}
			offset += 8 + size + (size & 1);
		}
		if (pcm == null || rate == 0)
		{
			return null;
		}
		var stream = new AudioStreamWav
		{
			Format = bits == 8 ? AudioStreamWav.FormatEnum.Format8Bits : AudioStreamWav.FormatEnum.Format16Bits,
			MixRate = (int)rate,
			Stereo = channels >= 2,
			Data = pcm,
		};
		return stream;
	}

	/// <summary>Execute one drained command row (tab-delimited).</summary>
	public void Execute(string row)
	{
		string[] fields = row.Split('\t');
		switch (fields[0])
		{
			case "music_start":
				StartMusic(fields[1], fields.Length > 2 ? fields[2] : null);
				break;
			case "music_fade":
				BeginFade(double.Parse(fields[1]));
				break;
			case "music_stop":
				StopMusic();
				break;
			case "music_volume":
				_musicUserVolume = float.Parse(fields[1]);
				ApplyMusicVolume();
				break;
			case "se_start":
				StartSe(int.Parse(fields[1]), fields[2], int.Parse(fields[3]), fields[4] == "1");
				break;
			case "se_stop":
				StopSe(int.Parse(fields[1]));
				break;
			case "se_volume":
				WriteSeVolume(int.Parse(fields[1]), int.Parse(fields[2]));
				break;
		}
	}

	private void ApplyMusicVolume()
	{
		if (_musicPlayer == null || _fading)
		{
			return;
		}
		_musicPlayer.VolumeDb = VolumeDbForRatio(_musicUserVolume / 10.0f);
	}

	private void StartMusic(string member, string? loopMember)
	{
		if (_musicPlayer == null)
		{
			return;
		}
		AudioStream? stream = DecodeMember(member);
		if (stream == null)
		{
			return;
		}
		// Neither the intro nor a plain single loops: singles retire at
		// natural end in the retail generation (GPL nextStream chaining
		// only exists for the oggA/oggB pair form).
		if (stream is AudioStreamOggVorbis ogg)
		{
			ogg.Loop = false;
		}
		_fading = false;
		_musicPlayer.Stream = stream;
		_musicPlayer.VolumeDb = VolumeDbForRatio(_musicUserVolume / 10.0f);
		_musicPlayer.Play();
		_musicLoopMember = loopMember;
		_musicInIntro = loopMember != null;
		MusicStarts++;
		LogEvent("music_start", member + (loopMember != null ? "->" + loopMember : ""));
	}

	private void BeginFade(double durationMs)
	{
		_fadeTotalMs = Math.Max(1.0, durationMs);
		_fadeRemainingMs = _fadeTotalMs;
		_fading = true;
		MusicFades++;
		LogEvent("music_fade", durationMs + "ms");
	}

	private void StopMusic()
	{
		_musicPlayer?.Stop();
		_musicLoopMember = null;
		_musicInIntro = false;
		_fading = false;
		MusicStops++;
		LogEvent("music_stop", "");
	}

	private void StartSe(int channel, string member, int volume, bool looping)
	{
		if (channel < 0 || channel >= _sePlayers.Length)
		{
			return;
		}
		AudioStream? stream = DecodeMember(member);
		if (stream == null)
		{
			return;
		}
		if (stream is AudioStreamWav wav)
		{
			wav.LoopMode = looping ? AudioStreamWav.LoopModeEnum.Forward : AudioStreamWav.LoopModeEnum.Disabled;
		}
		var player = _sePlayers[channel];
		if (player == null)
		{
			player = new AudioStreamPlayer { Bus = "Master" };
			AddChild(player);
			_sePlayers[channel] = player;
		}
		player.Stop();
		player.Stream = stream;
		float ratio = Math.Clamp(volume, 0, 255) / 255.0f;
		_seVolumes[channel] = ratio;
		player.VolumeDb = VolumeDbForRatio(ratio);
		player.Play();
		SeStarts++;
	}

	private void StopSe(int channel)
	{
		if (channel < 0 || channel >= _sePlayers.Length)
		{
			return;
		}
		_sePlayers[channel]?.Stop();
		SeStops++;
	}

	private void WriteSeVolume(int channel, int volume)
	{
		if (channel < 0 || channel >= _sePlayers.Length)
		{
			return;
		}
		float ratio = Math.Clamp(volume, 0, 255) / 255.0f;
		_seVolumes[channel] = ratio;
		if (_sePlayers[channel] != null)
		{
			_sePlayers[channel]!.VolumeDb = VolumeDbForRatio(ratio);
		}
		SeVolumeWrites++;
	}

	public override void _Process(double delta)
	{
		// Fade ramp: linear amplitude ratio over the command's duration,
		// then stop. GPL steps its logarithmic dB ramp per 33ms frame.
		if (_fading && _musicPlayer != null)
		{
			_fadeRemainingMs -= delta * 1000.0;
			float ratio = (float)Math.Max(0.0, _fadeRemainingMs / _fadeTotalMs);
			_musicPlayer.VolumeDb = VolumeDbForRatio(ratio * (_musicUserVolume / 10.0f));
			if (_fadeRemainingMs <= 0.0)
			{
				// Playback consequence of the fade command, not a fresh
				// command-driven stop: stop without touching MusicStops.
				_musicPlayer?.Stop();
				_musicLoopMember = null;
				_musicInIntro = false;
				_fading = false;
				FadeCompletions++;
				LogEvent("fade_complete", "");
			}
		}
		// Intro-to-loop chaining: when the intro finishes, arm the loop
		// member with native looping. Frame-granular seam documented above.
		if (_musicInIntro && _musicPlayer != null && !_musicPlayer.Playing && _musicLoopMember != null)
		{
			AudioStream? loop = DecodeMember(_musicLoopMember);
			if (loop is AudioStreamOggVorbis ogg)
			{
				ogg.Loop = true;
				_musicPlayer.Stream = ogg;
				if (!_fading)
				{
					_musicPlayer.Play();
				}
				_musicInIntro = false;
				LoopChains++;
				LogEvent("loop_chain", _musicLoopMember);
			}
		}
	}

	/// <summary>Evidence snapshot for the host validation report.</summary>
	public Dictionary<string, object> Evidence()
	{
		return new Dictionary<string, object>
		{
			["music_starts"] = MusicStarts,
			["music_fades"] = MusicFades,
			["music_stops"] = MusicStops,
			["fade_completions"] = FadeCompletions,
			["se_starts"] = SeStarts,
			["se_stops"] = SeStops,
			["se_volume_writes"] = SeVolumeWrites,
			["decode_failures"] = DecodeFailures,
			["members_loaded"] = MembersLoaded,
			["loop_chains"] = LoopChains,
			["event_log"] = EventLog,
		};
	}
}
