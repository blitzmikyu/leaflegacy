using Godot;
using System;
using System.Collections.Generic;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Reflection;
using System.Text;
using System.Text.Json;

/// <summary>
/// Godot host spike for the suite-owned leaf-legacy Rust engine core.
/// The engine composites frames byte-exactly inside Rust; this shell only
/// pumps virtual frames, blits the framebuffer, and forwards input.
///
/// Evidence mode (env LL_EVIDENCE_OUT set): scripted click-through identical
/// to the Rust harness; hashes frames at stop edges and writes a JSON report.
/// Interactive mode: click/keyboard advance, blit at 60fps.
/// </summary>
public partial class Main : Control
{
	private const string Lib = "leaflegacy_ffi";

	static Main()
	{
		NativeLibrary.SetDllImportResolver(typeof(Main).Assembly, ResolveNative);
	}

	/// <summary>
	/// .NET's default probing does not reliably find the Rust cdylib when the
	/// project runs through the Godot editor binary (deps.json has no native
	/// asset entry and LD_LIBRARY_PATH propagation is inconsistent). Resolve
	/// explicitly: env override first, then the project directory (where the
	/// spike run script copies the .so), then the managed assembly directory.
	/// </summary>
	private static IntPtr ResolveNative(string libraryName, Assembly assembly, DllImportSearchPath? searchPath)
	{
		if (libraryName != Lib)
		{
			return IntPtr.Zero;
		}
		var candidates = new List<string>();
		string? envPath = System.Environment.GetEnvironmentVariable("LL_FFI_PATH");
		if (!string.IsNullOrEmpty(envPath))
		{
			candidates.Add(envPath);
		}
		string projectDir = ProjectSettings.GlobalizePath("res://");
		candidates.Add(Path.Combine(projectDir, "libleaflegacy_ffi.so"));
		string? assemblyDir = Path.GetDirectoryName(assembly.Location);
		if (!string.IsNullOrEmpty(assemblyDir))
		{
			candidates.Add(Path.Combine(assemblyDir, "libleaflegacy_ffi.so"));
		}
		foreach (string candidate in candidates)
		{
			if (File.Exists(candidate) && NativeLibrary.TryLoad(candidate, out IntPtr handle))
			{
				return handle;
			}
		}
		// On Android the cdylib rides in the APK native library directory,
		// which the platform loader already searches by soname; returning
		// Zero here hands resolution back to the default DllImport probing.
		// The desktop spike always hits one of the file candidates above.
		return IntPtr.Zero;
	}

	[DllImport(Lib)] private static extern IntPtr ll_session_create(
		byte[] gameDir, UIntPtr gameDirLen, byte[] sdtPak, UIntPtr sdtPakLen,
		byte[] font, UIntPtr fontLen, uint msgWait, ulong maxInstructions, ulong maxFrames,
		byte[] saveDir, UIntPtr saveDirLen);
	[DllImport(Lib)] private static extern void ll_session_destroy(IntPtr handle);
	[DllImport(Lib)] private static extern uint ll_pump_frame(IntPtr handle, [MarshalAs(UnmanagedType.I1)] bool click);
	[DllImport(Lib)] private static extern uint ll_phase(IntPtr handle);
	[DllImport(Lib)] private static extern ulong ll_frame_counter(IntPtr handle);
	[DllImport(Lib)] private static extern uint ll_total_stops(IntPtr handle);
	[DllImport(Lib)] private static extern int ll_copy_frame(IntPtr handle, byte[] outp, UIntPtr outLen);
	[DllImport(Lib)] private static extern int ll_outcome(IntPtr handle, byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern int ll_last_error(byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern int ll_position(IntPtr handle, byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern int ll_choice_count(IntPtr handle);
	[DllImport(Lib)] private static extern int ll_choice_text(IntPtr handle, uint index, byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern int ll_choice_highlight(IntPtr handle, int index);
	[DllImport(Lib)] private static extern int ll_choice_select(IntPtr handle, uint index);
	[DllImport(Lib)] private static extern int ll_choice_rect(IntPtr handle, uint index, int[] outp);
	[DllImport(Lib)] private static extern int ll_audio_drain(IntPtr handle, byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern int ll_audio_member_copy(IntPtr handle, byte[] member, UIntPtr memberLen, byte[] outp, UIntPtr outLen);
	[DllImport(Lib)] private static extern int ll_set_skip_input(IntPtr handle, [MarshalAs(UnmanagedType.I1)] bool ctrlSkip, [MarshalAs(UnmanagedType.I1)] bool readSkipToggle);
	[DllImport(Lib)] private static extern uint ll_skip_state(IntPtr handle);
	[DllImport(Lib)] private static extern uint ll_save_state(IntPtr handle);
	[DllImport(Lib)] private static extern int ll_save_write(IntPtr handle, uint slot);
	[DllImport(Lib)] private static extern int ll_save_load(IntPtr handle, uint slot);
	[DllImport(Lib)] private static extern int ll_save_slot_info(IntPtr handle, uint slot, ulong[] outTime, byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern int ll_save_flush_flags(IntPtr handle);
	[DllImport(Lib)] private static extern int ll_backlog_len(IntPtr handle);
	[DllImport(Lib)] private static extern int ll_backlog_text(IntPtr handle, uint index, byte[] buf, UIntPtr bufLen);
	[DllImport(Lib)] private static extern uint ll_backlog_open(IntPtr handle);
	[DllImport(Lib)] private static extern uint ll_backlog_input(IntPtr handle, [MarshalAs(UnmanagedType.I1)] bool up, [MarshalAs(UnmanagedType.I1)] bool down, [MarshalAs(UnmanagedType.I1)] bool cancel);
	[DllImport(Lib)] private static extern uint ll_backlog_is_open(IntPtr handle);

	private const int FrameWidth = 800;
	private const int FrameHeight = 600;

	private IntPtr _session = IntPtr.Zero;
	private byte[] _frameBytes = new byte[FrameWidth * FrameHeight * 4];
	private TextureRect? _surface;
	private ImageTexture? _texture;
	private bool _clickHeld;

	// Evidence mode state.
	private bool _evidenceMode;
	private string _evidenceOut = "";
	private uint _inputAdvances = 200;
	private uint _choiceIndex;
	private bool _pendingClick;
	private uint _advances;
	private string _outcome = "";
	private readonly List<Dictionary<string, object>> _captures = new();
	private readonly List<Dictionary<string, object>> _choiceRecords = new();
	private ulong _pumpIterations;
	private int _keyboardHighlight = -1;
	private int _hoverHighlight = -1;
	private AudioSink? _audioSink;
	private bool _readSkipKeyHeld;
	private bool _skipInputWasActive;
	private bool _backlogKeyHeld;
	private bool _backlogOpen;
	private bool _saveKeyHeld;
	private bool _loadKeyHeld;
	private bool _touchClickPending;
	private readonly HashSet<int> _activeTouches = new();
	// Gamepad translation layer (GamepadInput.cs): platform-agnostic pad
	// semantics feeding the same engine surfaces as the keyboard bindings.
	// The snapshot refreshes once per pump iteration in interactive mode.
	private readonly GamepadInput _gamepad = new();
	private GamepadInput.Snapshot _pad;

	/// <summary>
	/// Screen-touch handling for Android: a single-finger tap release is
	/// the advance click (consumed in _Process); a second finger landing
	/// while one is down opens/closes the backlog display, mirroring the
	/// desktop F1 binding. Multi-touch choice rows still hit-test through
	/// the tap-click path because choice hit rectangles use the release
	/// position.
	/// </summary>
	public override void _Input(InputEvent inputEvent)
	{
		// Gamepad buttons/motion feed the translation layer; the snapshot
		// edge synthesis happens once per frame in _Process.
		if (_gamepad.HandleEvent(inputEvent))
		{
			return;
		}
		if (inputEvent is InputEventScreenTouch touch)
		{
			if (touch.Pressed)
			{
				_activeTouches.Add(touch.Index);
				if (_activeTouches.Count == 2)
				{
					// Two-finger gesture: backlog toggle, same binding as F1.
					if (!_backlogOpen)
					{
						if (_session != IntPtr.Zero)
						{
							ll_backlog_open(_session);
							_backlogOpen = true;
						}
					}
					else if (_session != IntPtr.Zero)
					{
						ll_backlog_input(_session, false, false, true);
						_backlogOpen = false;
					}
				}
			}
			else
			{
				_activeTouches.Remove(touch.Index);
				if (_activeTouches.Count == 0)
				{
					_touchClickPending = true;
				}
			}
		}
	}

	private static byte[] Utf8(string text) => Encoding.UTF8.GetBytes(text);

	/// <summary>
	/// Platform fallback font probe. Android ships the Noto CJK family in
	/// /system/fonts; desktop Linux evidence runs pass LL_FONT explicitly,
	/// so this chain is only for interactive runs. The fallback font only
	/// backs glyphs outside the retail bitmap font coverage (overlay text).
	/// </summary>
	private static string FindSystemFont()
	{
		string[] candidates =
		{
			"/system/fonts/NotoSansCJK-Regular.ttc",
			"/system/fonts/NotoSansJP-Regular.otf",
			"/system/fonts/DroidSansFallbackFull.ttf",
			"/system/fonts/DroidSansFallback.ttf",
			"/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
		};
		foreach (string candidate in candidates)
		{
			if (File.Exists(candidate))
			{
				return candidate;
			}
		}
		return "";
	}

	private static string ReadString(Func<IntPtr, byte[], UIntPtr, int> reader, IntPtr handle)
	{
		var buf = new byte[4096];
		int written = reader(handle, buf, (UIntPtr)buf.Length);
		return written < 0 ? "" : Encoding.UTF8.GetString(buf, 0, written);
	}

	private static string LastError()
	{
		var buf = new byte[2048];
		int written = ll_last_error(buf, (UIntPtr)buf.Length);
		return Encoding.UTF8.GetString(buf, 0, Math.Max(0, written));
	}

	public override void _Ready()
	{
		// Synthetic gamepad validation: drives the translation layer with
		// scripted joypad events, writes a JSON report, and exits before any
		// engine session exists. Headless-safe — no device required.
		if ((System.Environment.GetEnvironmentVariable("LL_GAMEPAD_SELFTEST") ?? "").Length > 0)
		{
			string outPath = System.Environment.GetEnvironmentVariable("LL_GAMEPAD_SELFTEST_OUT") ?? "/tmp/gamepad-selftest.json";
			int rc = GamepadSelftest.Run(outPath);
			GetTree().Quit(rc);
			return;
		}
		_surface = GetNode<TextureRect>("GameSurface");

		string gameDir = System.Environment.GetEnvironmentVariable("LL_GAME_DIR") ?? "";
		string sdtPak = System.Environment.GetEnvironmentVariable("LL_SDT_PAK") ?? "";
		string fontPath = System.Environment.GetEnvironmentVariable("LL_FONT") ?? "";
		string saveDir = System.Environment.GetEnvironmentVariable("LL_SAVE_DIR") ?? "";
		_evidenceOut = System.Environment.GetEnvironmentVariable("LL_EVIDENCE_OUT") ?? "";
		_evidenceMode = _evidenceOut.Length > 0;
		// Android launch: the launcher activity forwards the game/save roots
		// as Godot user args after `--` (the same contract the WA2 leafavg
		// lane uses). User args win over env vars when both are present.
		if (OS.GetName() == "Android" || gameDir.Length == 0)
		{
			string[] userArgs = OS.GetCmdlineUserArgs();
			for (int i = 0; i < userArgs.Length; i++)
			{
				if (userArgs[i] == "--game-dir" && i + 1 < userArgs.Length)
				{
					gameDir = userArgs[i + 1];
					i++;
				}
				else if (userArgs[i] == "--sdt-pak" && i + 1 < userArgs.Length)
				{
					sdtPak = userArgs[i + 1];
					i++;
				}
				else if (userArgs[i] == "--save-dir" && i + 1 < userArgs.Length)
				{
					saveDir = userArgs[i + 1];
					i++;
				}
				else if (userArgs[i] == "--font" && i + 1 < userArgs.Length)
				{
					fontPath = userArgs[i + 1];
					i++;
				}
			}
		}
		if (uint.TryParse(System.Environment.GetEnvironmentVariable("LL_INPUT_ADVANCES"), out uint configured))
		{
			_inputAdvances = configured;
		}
		if (uint.TryParse(System.Environment.GetEnvironmentVariable("LL_CHOICE_INDEX"), out uint configuredChoice))
		{
			_choiceIndex = configuredChoice;
		}
		if (!_evidenceMode)
		{
			_inputAdvances = uint.MaxValue;
		}
		if (gameDir.Length == 0)
		{
			GD.PrintErr("game directory missing: set LL_GAME_DIR or pass --game-dir");
			GetTree().Quit(1);
			return;
		}
		if (fontPath.Length == 0)
		{
			fontPath = FindSystemFont();
		}
		if (fontPath.Length == 0)
		{
			GD.PrintErr("no fallback font: set LL_FONT or pass --font");
			GetTree().Quit(1);
			return;
		}
		byte[] fontBytes = File.ReadAllBytes(fontPath);
		byte[] gameDirBytes = Utf8(gameDir);
		byte[] sdtBytes = Utf8(sdtPak);
		byte[] saveDirBytes = Utf8(saveDir);
		_session = ll_session_create(
			gameDirBytes, (UIntPtr)gameDirBytes.Length,
			sdtBytes, (UIntPtr)sdtBytes.Length,
			fontBytes, (UIntPtr)fontBytes.Length,
			2, 200_000, 500_000,
			saveDirBytes, (UIntPtr)saveDirBytes.Length);
		if (_session == IntPtr.Zero)
		{
			GD.PrintErr("session creation failed: " + LastError());
			GetTree().Quit(1);
			return;
		}
		GD.Print("leaf-legacy session created");

		_audioSink = new AudioSink();
		_audioSink.MemberReader = ReadAudioMember;
		AddChild(_audioSink);
	}

	/// <summary>
	/// Member byte access for the audio sink: size query then copy through
	/// ll_audio_member_copy. Returns null when the member cannot be read.
	/// </summary>
	private byte[]? ReadAudioMember(string member)
	{
		byte[] nameBytes = Utf8(member);
		int result = ll_audio_member_copy(_session, nameBytes, (UIntPtr)nameBytes.Length, Array.Empty<byte>(), UIntPtr.Zero);
		if (result >= 0)
		{
			// Zero-length read means the copy "succeeded" with no bytes —
			// only valid for the degenerate zero-byte member; treat as absent.
			if (result == 0)
			{
				string error = LastError();
				if (error.Length > 0)
				{
					GD.PrintErr($"audio member {member}: {error}");
					return null;
				}
			}
			return Array.Empty<byte>();
		}
		int needed = -result;
		var buf = new byte[needed];
		int copied = ll_audio_member_copy(_session, nameBytes, (UIntPtr)nameBytes.Length, buf, (UIntPtr)buf.Length);
		if (copied <= 0)
		{
			GD.PrintErr($"audio member {member}: {LastError()}");
			return null;
		}
		return buf;
	}

	/// <summary>
	/// Drain the engine's audio command FIFO after each pump and execute
	/// the rows in the playback sink. The drain buffer is fixed at 4096 —
	/// a frame of script audio activity is far smaller.
	/// </summary>
	private void DrainAudioCommands()
	{
		if (_audioSink == null)
		{
			return;
		}
		var buf = new byte[16384];
		int written = ll_audio_drain(_session, buf, (UIntPtr)buf.Length);
		if (written < 0)
		{
			GD.PrintErr("audio drain overflow: " + LastError());
			return;
		}
		if (written == 0)
		{
			return;
		}
		string text = Encoding.UTF8.GetString(buf, 0, written);
		foreach (string row in text.Split('\n', StringSplitOptions.RemoveEmptyEntries))
		{
			_audioSink.Execute(row.Trim());
		}
	}

	public override void _Process(double delta)
	{
		if (_session == IntPtr.Zero || _outcome.Length > 0)
		{
			return;
		}
		_pumpIterations++;
		if (_pumpIterations > 2_000_000)
		{
			FinishEvidence("driver-iteration-limit");
			return;
		}

		bool click = false;
		if (_evidenceMode)
		{
			click = _pendingClick;
			_pendingClick = false;
		}
		else
		{
			// Gamepad snapshot: edges synthesized once per frame after the
			// input pump has delivered this frame's joypad events.
			_pad = _gamepad.TakeSnapshot();
			bool acceptJust = Input.IsActionJustPressed("ui_accept") || _pad.ConfirmEdge;
			bool mouseJust = Input.IsMouseButtonPressed(MouseButton.Left) && !_clickHeld;
			_clickHeld = Input.IsMouseButtonPressed(MouseButton.Left);
			// Touch advance: a single-finger screen tap is the retail advance
			// click. Godot surfaces touch as InputEventScreenTouch in _Input;
			// the edge is recorded there because IsMouseButtonPressed does
			// not cover touch when mouse emulation is disabled.
			if (_touchClickPending)
			{
				mouseJust = true;
				_touchClickPending = false;
			}
			// Skip input surface (patch 0112 semantics): held Ctrl is the
			// retail ctrl-skip fast-forward (GPL keyState.data_skip), and F5
			// edge-toggles the already-read skip mode (GPL ID_READSKIP). The
			// engine is the authority for what either one interrupts. Gamepad:
			// R1/L2 held mirrors Ctrl, Select edge mirrors F5.
			bool ctrlSkip = Input.IsPhysicalKeyPressed(Key.Ctrl) || _pad.CtrlSkipHeld;
			bool f5Held = Input.IsPhysicalKeyPressed(Key.F5);
			bool readSkipToggle = (f5Held && !_readSkipKeyHeld) || _pad.ReadSkipEdge;
			_readSkipKeyHeld = f5Held;
			if (ctrlSkip || readSkipToggle || _skipInputWasActive)
			{
				ll_set_skip_input(_session, ctrlSkip, readSkipToggle);
				_skipInputWasActive = ctrlSkip || readSkipToggle;
			}
			// Backlog/save surface (patch 0113 semantics): F1 opens the
			// backlog display; while open, up/down scroll and Escape/F1 or
			// down-past-bottom close it. F2/F3 quick-save/load slot 1.
			// The engine is the modal authority: while the display is open
			// text advance suspends inside the core.
			bool f1Edge = (Input.IsPhysicalKeyPressed(Key.F1) && !_backlogKeyHeld) || _pad.BacklogEdge;
			_backlogKeyHeld = Input.IsPhysicalKeyPressed(Key.F1);
			if (f1Edge)
			{
				if (!_backlogOpen)
				{
					ll_backlog_open(_session);
					_backlogOpen = true;
				}
				else
				{
					ll_backlog_input(_session, false, false, true);
					_backlogOpen = false;
				}
			}
			if (_backlogOpen)
			{
				bool upEdge = Input.IsActionJustPressed("ui_up") || _pad.UpEdge;
				bool downEdge = Input.IsActionJustPressed("ui_down") || _pad.DownEdge;
				bool cancelEdge = Input.IsActionJustPressed("ui_cancel") || _pad.CancelEdge;
				if (upEdge || downEdge || cancelEdge)
				{
					ll_backlog_input(_session, upEdge, downEdge, cancelEdge);
				}
				if (cancelEdge)
				{
					_backlogOpen = false;
				}
				// Down-past-bottom closes inside the engine; resync the
				// host-side flag through the state probe.
				_backlogOpen = ll_backlog_is_open(_session) != 0;
				click = false;
			}
			bool f2Edge = Input.IsPhysicalKeyPressed(Key.F2) && !_saveKeyHeld;
			_saveKeyHeld = Input.IsPhysicalKeyPressed(Key.F2);
			bool f3Edge = Input.IsPhysicalKeyPressed(Key.F3) && !_loadKeyHeld;
			_loadKeyHeld = Input.IsPhysicalKeyPressed(Key.F3);
			if (f2Edge)
			{
				int written = ll_save_write(_session, 1);
				GD.Print(written == 1 ? "saved slot 1" : "save unavailable (not at a stop/choice or no save dir)");
			}
			if (f3Edge)
			{
				int loaded = ll_save_load(_session, 1);
				GD.Print(loaded == 1 ? "loaded slot 1" : "no save in slot 1");
			}
			if (ll_phase(_session) == 3)
			{
				// Choice interaction consumes input instead of advancing text.
				HandleChoiceInput(acceptJust, mouseJust);
				click = false;
			}
			else
			{
				click = acceptJust || mouseJust;
			}
		}

		if (_pumpIterations % 600 == 1)
		{
			GD.Print($"pump {_pumpIterations}: phase={ll_phase(_session)} frames={ll_frame_counter(_session)}");
		}
		uint events = ll_pump_frame(_session, click);
		if ((events & 0xFFFF0000) != 0)
		{
			GD.PrintErr("pump error: " + LastError());
			FinishEvidence("pump-error");
			return;
		}
		DrainAudioCommands();
		if (_pumpIterations % 600 == 0)
		{
			ll_save_flush_flags(_session);
		}

		bool frameDirty = true;
		if ((events & 1) != 0)
		{
			// Stop edge reached this frame.
			if (_evidenceMode)
			{
				CaptureStop();
			}
			if (_advances < _inputAdvances)
			{
				_advances++;
				if (_evidenceMode)
				{
					_pendingClick = true;
				}
			}
			else
			{
				FinishEvidence("advance-limit");
				frameDirty = false;
			}
		}
		if ((events & 8) != 0)
		{
			HandleChoicePresented();
		}
		if ((events & 4) != 0)
		{
			string terminal = ReadString(ll_outcome, _session);
			FinishEvidence(terminal.Length > 0 ? terminal : "terminal");
		}
		// Evidence mode never displays anything; captures copy the frame at
		// stop edges, so the per-frame blit is pure cost there. Interactive
		// mode blits every frame.
		if (frameDirty && !_evidenceMode)
		{
			BlitFrame();
		}
	}

	private string ReadChoiceText(uint index)
	{
		var buf = new byte[1024];
		int written = ll_choice_text(_session, index, buf, (UIntPtr)buf.Length);
		return written < 0 ? "" : Encoding.UTF8.GetString(buf, 0, written);
	}

	/// <summary>
	/// Choice presentation: in evidence mode, resolve immediately with the
	/// scripted row; in interactive mode the rows wait for player input.
	/// </summary>
	private void HandleChoicePresented()
	{
		int count = ll_choice_count(_session);
		var rows = new List<string>();
		for (uint row = 0; row < count; row++)
		{
			rows.Add(ReadChoiceText(row));
		}
		_keyboardHighlight = -1;
		_hoverHighlight = -1;
		GD.Print($"choice presented: {count} rows");
		if (_evidenceMode)
		{
			uint selected = Math.Min(_choiceIndex, (uint)Math.Max(0, count - 1));
			// Capture the presentation frame before resolving.
			int copied = ll_copy_frame(_session, _frameBytes, (UIntPtr)_frameBytes.Length);
			string hash = copied == 0
				? Convert.ToHexString(SHA256.HashData(_frameBytes)).ToLowerInvariant()
				: "";
			if (ll_choice_select(_session, selected) != 0)
			{
				GD.PrintErr("choice select failed: " + LastError());
				FinishEvidence("choice-error");
				return;
			}
			_choiceRecords.Add(new Dictionary<string, object>
			{
				["rows"] = rows,
				["selected_index"] = selected,
				["selected_text"] = rows.Count > 0 ? rows[(int)selected] : "",
				["frame_number"] = ll_frame_counter(_session),
				["position"] = ReadString(ll_position, _session),
				["presentation_rgba_sha256"] = hash,
			});
		}
	}

	/// <summary>
	/// Interactive choice input: mouse hover hit-tests row rectangles through
	/// the FFI layout, click selects; up/down keys cycle the highlight per
	/// the retail selectExec semantics and accept selects the highlight.
	/// </summary>
	private void HandleChoiceInput(bool acceptJust, bool mouseJust)
	{
		int count = ll_choice_count(_session);
		if (count <= 0 || _surface == null)
		{
			return;
		}

		// Keyboard/gamepad navigation mirrors GPL selectExec: no highlight
		// yet means up/down start at row 0; cycling wraps. Gamepad D-pad and
		// left-stick directions map onto the same up/down edges.
		bool padUp = _pad.UpEdge;
		bool padDown = _pad.DownEdge;
		if (Input.IsActionJustPressed("ui_down") || Input.IsActionJustPressed("ui_up")
			|| padUp || padDown)
		{
			if (Input.IsActionJustPressed("ui_down") || padDown)
			{
				_keyboardHighlight = _keyboardHighlight < 0 ? 0 : (_keyboardHighlight + 1) % count;
			}
			else
			{
				_keyboardHighlight = _keyboardHighlight < 0 ? 0 : (_keyboardHighlight - 1 + count) % count;
			}
			ll_choice_highlight(_session, _keyboardHighlight);
		}

		// Mouse hover: map the cursor into 800x600 viewport coordinates and
		// hit-test row rectangles.
		Vector2 local = _surface.GetLocalMousePosition();
		Vector2 extent = _surface.Size;
		int hover = -1;
		if (extent.X > 0 && extent.Y > 0)
		{
			float vx = local.X / extent.X * FrameWidth;
			float vy = local.Y / extent.Y * FrameHeight;
			var rectBuf = new int[4];
			for (uint row = 0; row < count; row++)
			{
				if (ll_choice_rect(_session, row, rectBuf) != 0)
				{
					continue;
				}
				if (vx >= rectBuf[0] && vx < rectBuf[0] + rectBuf[2]
					&& vy >= rectBuf[1] && vy < rectBuf[1] + rectBuf[3])
				{
					hover = (int)row;
					break;
				}
			}
		}
		if (hover != _hoverHighlight)
		{
			_hoverHighlight = hover;
			if (hover >= 0)
			{
				_keyboardHighlight = hover;
				ll_choice_highlight(_session, hover);
			}
		}

		int selected = -1;
		if (mouseJust && hover >= 0)
		{
			selected = hover;
		}
		else if (acceptJust && _keyboardHighlight >= 0)
		{
			selected = _keyboardHighlight;
		}
		if (selected >= 0)
		{
			if (ll_choice_select(_session, (uint)selected) != 0)
			{
				GD.PrintErr("choice select failed: " + LastError());
			}
			else
			{
				GD.Print("choice selected: row " + selected);
				_keyboardHighlight = -1;
				_hoverHighlight = -1;
			}
		}
	}

	private void CaptureStop()
	{
		int copied = ll_copy_frame(_session, _frameBytes, (UIntPtr)_frameBytes.Length);
		if (copied != 0)
		{
			GD.PrintErr("copy_frame failed: " + LastError());
			return;
		}
		uint stopIndex = ll_total_stops(_session);
		ulong frameNumber = ll_frame_counter(_session);
		string hash = Convert.ToHexString(SHA256.HashData(_frameBytes)).ToLowerInvariant();
		_captures.Add(new Dictionary<string, object>
		{
			["stop_index"] = stopIndex,
			["frame_number"] = frameNumber,
			["rgba_sha256"] = hash,
			["position"] = ReadString(ll_position, _session),
		});
	}

	private void BlitFrame()
	{
		if (_surface == null)
		{
			return;
		}
		if (ll_copy_frame(_session, _frameBytes, (UIntPtr)_frameBytes.Length) != 0)
		{
			return;
		}
		var image = Image.CreateFromData(FrameWidth, FrameHeight, false, Image.Format.Rgba8, _frameBytes);
		if (_texture == null)
		{
			_texture = ImageTexture.CreateFromImage(image);
			_surface.Texture = _texture;
		}
		else
		{
			_texture.Update(image);
		}
	}

	private void FinishEvidence(string outcome)
	{
		if (_outcome.Length > 0)
		{
			return;
		}
		_outcome = outcome;
		if (_evidenceMode)
		{
			var report = new Dictionary<string, object>
			{
				["execution_model"] = "godot-ffi-frame-driven",
				["outcome"] = outcome,
				["frames_pumped"] = ll_frame_counter(_session),
				["total_stops"] = ll_total_stops(_session),
				["advances"] = _advances,
				["pump_iterations"] = _pumpIterations,
				["captures"] = _captures,
				["choices"] = _choiceRecords,
				["audio"] = _audioSink?.Evidence() ?? new Dictionary<string, object>(),
			};
			string json = JsonSerializer.Serialize(report, new JsonSerializerOptions { WriteIndented = true });
			File.WriteAllText(_evidenceOut, json);
			GD.Print("evidence written: " + outcome);
		}
		else
		{
			GD.Print("session outcome: " + outcome);
		}
		GetTree().Quit();
	}

	public override void _ExitTree()
	{
		if (_session != IntPtr.Zero)
		{
			ll_session_destroy(_session);
			_session = IntPtr.Zero;
		}
	}
}
