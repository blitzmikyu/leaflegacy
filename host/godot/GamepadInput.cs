using Godot;
using System;
using System.Collections.Generic;

/// <summary>
/// Leaf-legacy gamepad input translation (Tier 1, engine-generic and
/// platform-agnostic). Maps Godot joypad buttons and axes onto the host
/// input semantics documented in Main.cs — confirm/advance, cancel, skip
/// (ctrl + read-skip toggle), backlog, quicksave/quickload, and choice
/// navigation — following the suite baseline layout of patch 0001:
///
///   A / R2 / X     confirm + advance        (leaf: ui_accept click)
///   B              cancel / close backlog   (leaf: ui_cancel / backlog close)
///   Y / L1         backlog open/close       (leaf: F1 binding)
///   R1 / L2        ctrl-skip fast-forward   (leaf: held Ctrl, GPL data_skip)
///   Select         read-skip mode toggle    (leaf: F5 binding)
///   Start          system menu placeholder  (consumed, unbound — see lane report)
///   D-pad / stick  arrows                   (leaf: choice highlight + backlog scroll)
///
/// The class is a pure translation layer: it consumes Godot input events
/// (button edges plus analog axis state) and exposes a per-frame snapshot
/// that the host loop ORs with the keyboard/mouse/touch surfaces. No
/// engine semantics live here — the runtime core stays the authority for
/// what ctrl-skip interrupts or how choices cycle.
///
/// Device-compatibility note (from leafavg patch 0075): Godot Android maps
/// DPAD keycodes as raw buttons while the fallback controller mapping
/// expects the D-pad as hat axes. The 0075 fix lives in the Java activity
/// and translates key events into joyhat() before Godot ever sees them, so
/// the C# layer simply reads whichever surface arrives: DpadUp/Down/Left/
/// Right button presses, the hat axes, or the left stick. All three feed
/// the same logical direction state below, which is why this translation
/// is correct on both desktop and Android without any platform branches.
/// The second 0075 fix (controllers absent from startup enumeration) is
/// also an Android-embedding concern handled activity-side; desktop Godot
/// enumerates evdev devices correctly.
/// </summary>
public sealed class GamepadInput
{
	/// <summary>Analog stick dead zone for direction synthesis. 0.45 matches
	/// the suite Android baseline (patch 0001) — high enough that worn
	/// stick drift never generates phantom choice movement.</summary>
	public const float StickDeadZone = 0.45f;

	/// <summary>Hat axis threshold. Digital hats report exactly -1/0/1, but
	/// a centered-window comparison keeps noise from sub-threshold jitter
	/// out of the direction state.</summary>
	public const float HatThreshold = 0.5f;

	/// <summary>Analog trigger threshold for the digital R2/L2 semantics.</summary>
	public const float TriggerThreshold = 0.5f;

	private enum Group { Confirm, Cancel, Backlog, CtrlSkip, ReadSkip }

	// Held contributions keyed by an opaque contributor id: joypad buttons
	// use their button index, trigger axes use a disjoint high range. A
	// group is held while ANY of its contributors is held — the multi-input
	// groups (confirm = A/X/R2, backlog = Y/L1, ctrl-skip = R1/L2) never
	// need refcounts because contributors are physically distinct controls.
	private readonly Dictionary<Group, HashSet<long>> _heldByGroup = new()
	{
		{ Group.Confirm, new HashSet<long>() },
		{ Group.Cancel, new HashSet<long>() },
		{ Group.Backlog, new HashSet<long>() },
		{ Group.CtrlSkip, new HashSet<long>() },
		{ Group.ReadSkip, new HashSet<long>() },
	};

	private static void SetContribution(Dictionary<Group, HashSet<long>> groups, Group group, long contributor, bool held)
	{
		if (held)
		{
			groups[group].Add(contributor);
		}
		else
		{
			groups[group].Remove(contributor);
		}
	}

	// Trigger-axis contributors use this offset so they never collide with
	// button-index contributors.
	private const long TriggerContributorBase = 1000;

	// D-pad button held contributions, tracked separately from the axis
	// contributions so releasing one source does not clear the other.
	private bool _dpadBtnUp;
	private bool _dpadBtnDown;
	private bool _dpadBtnLeft;
	private bool _dpadBtnRight;

	// Latest axis positions per device. Index layout is [device]; multiple
	// pads merge by strongest deflection in RefreshDirections.
	private readonly Dictionary<int, float> _stickX = new();
	private readonly Dictionary<int, float> _stickY = new();
	private readonly Dictionary<int, float> _hatX = new();
	private readonly Dictionary<int, float> _hatY = new();

	// Logical direction state synthesized from D-pad buttons, hat axes and
	// the left stick. Held state is what the host needs; edge detection
	// happens in TakeSnapshot against the previous snapshot.
	private bool _dirUp;
	private bool _dirDown;
	private bool _dirLeft;
	private bool _dirRight;

	/// <summary>Per-frame snapshot consumed by the host pump loop. Edge
	/// fields are true for exactly the frame the press began; held fields
	/// track the raw button/axis state.</summary>
	public struct Snapshot
	{
		public bool ConfirmEdge;    // A/X/R2 press edge -> advance click
		public bool CancelEdge;     // B press edge -> cancel/backlog close
		public bool BacklogEdge;    // Y/L1 press edge -> backlog toggle
		public bool CtrlSkipHeld;   // R1/L2 held -> ctrl-skip fast-forward
		public bool ReadSkipEdge;   // Select press edge -> read-skip toggle
		public bool UpEdge;         // direction press edges -> choice/backlog scroll
		public bool DownEdge;
		public bool LeftEdge;
		public bool RightEdge;
		public bool UpHeld;
		public bool DownHeld;
		/// True when any gamepad input is active this frame — hosts can use
		/// it for diagnostics or UI hints. Never gates behavior.
		public bool AnyActivity;
	}

	/// <summary>
	/// Feed one Godot input event. Call from the host's _Input override for
	/// InputEventJoypadButton and InputEventJoypadMotion events. Returns true
	/// when the event was gamepad input the translation layer consumes.
	/// </summary>
	public bool HandleEvent(InputEvent inputEvent)
	{
		if (inputEvent is InputEventJoypadButton button)
		{
			return HandleButton(button);
		}
		if (inputEvent is InputEventJoypadMotion motion)
		{
			return HandleMotion(motion);
		}
		return false;
	}

	private bool HandleButton(InputEventJoypadButton button)
	{
		bool pressed = button.Pressed;
		long contributor = (long)button.ButtonIndex;
		switch (button.ButtonIndex)
		{
			case JoyButton.A:
			case JoyButton.X:
				// A and X both confirm/advance (suite baseline: X = Space advance).
				SetContribution(_heldByGroup, Group.Confirm, contributor, pressed);
				return true;
			case JoyButton.B:
				SetContribution(_heldByGroup, Group.Cancel, contributor, pressed);
				return true;
			case JoyButton.Y:
			case JoyButton.LeftShoulder:
				// Y and L1 both toggle the backlog (suite baseline).
				SetContribution(_heldByGroup, Group.Backlog, contributor, pressed);
				return true;
			case JoyButton.RightShoulder:
				// R1 is ctrl-skip (suite baseline). Some pads also surface L2
				// as a digital button rather than an axis — treat it the same.
				SetContribution(_heldByGroup, Group.CtrlSkip, contributor, pressed);
				return true;
			case JoyButton.Back:
				// Select -> read-skip mode toggle. The leaf-legacy runtime has
				// no Tab-equivalent input, so the baseline Tab binding remaps
				// onto the engine's real read-skip surface (F5).
				SetContribution(_heldByGroup, Group.ReadSkip, contributor, pressed);
				return true;
			case JoyButton.DpadUp:
				_dpadBtnUp = pressed;
				RefreshDirections();
				return true;
			case JoyButton.DpadDown:
				_dpadBtnDown = pressed;
				RefreshDirections();
				return true;
			case JoyButton.DpadLeft:
				_dpadBtnLeft = pressed;
				RefreshDirections();
				return true;
			case JoyButton.DpadRight:
				_dpadBtnRight = pressed;
				RefreshDirections();
				return true;
			case JoyButton.Start:
				// System menu placeholder: consumed so the press never leaks
				// into confirm surfaces, deliberately unbound until the
				// system-UI lane lands (see lane report).
				return true;
			default:
				return false;
		}
	}

	private bool HandleMotion(InputEventJoypadMotion motion)
	{
		float value = motion.AxisValue;
		int device = motion.Device;
		switch (motion.Axis)
		{
			case JoyAxis.LeftX:
				_stickX[device] = value;
				RefreshDirections();
				return true;
			case JoyAxis.LeftY:
				_stickY[device] = value;
				RefreshDirections();
				return true;
			case JoyAxis.RightX:
			case JoyAxis.RightY:
				// Right stick is unbound in the leaf mapping (no cursor
				// semantics) but it is still gamepad motion.
				return true;
			case JoyAxis.TriggerLeft:
				// L2 analog trigger -> ctrl-skip while past half travel.
				SetContribution(_heldByGroup, Group.CtrlSkip,
					TriggerContributorBase + (long)JoyAxis.TriggerLeft,
					value > TriggerThreshold);
				return true;
			case JoyAxis.TriggerRight:
				// R2 analog trigger -> confirm/advance while past half travel.
				SetContribution(_heldByGroup, Group.Confirm,
					TriggerContributorBase + (long)JoyAxis.TriggerRight,
					value > TriggerThreshold);
				return true;
			default:
				// Axes outside the named range: some drivers surface the
				// D-pad hat as axis pairs here. Fold clearly digital positions
				// into the direction state — the C#-side complement of the
				// 0075 hat translation: whichever surface Godot delivers, the
				// logical directions end up correct.
				return HandleHatAxis(motion);
		}
	}

	private bool HandleHatAxis(InputEventJoypadMotion motion)
	{
		int axis = (int)motion.Axis;
		float value = motion.AxisValue;
		// Only track clearly digital positions (-1/0/1) to avoid swallowing
		// genuine analog noise from unrecognized axes.
		bool digital = Math.Abs(value) < 0.05f || Math.Abs(Math.Abs(value) - 1.0f) < 0.05f;
		if (!digital)
		{
			return true; // consumed but ignored — still gamepad motion
		}
		if (axis % 2 == 0)
		{
			_hatX[motion.Device] = value;
		}
		else
		{
			_hatY[motion.Device] = value;
		}
		RefreshDirections();
		return true;
	}

	/// <summary>
	/// Recompute the logical direction state from all contributing sources:
	/// D-pad buttons, hat axes (whichever axis surface delivered them) and
	/// the left stick past the dead zone.
	/// </summary>
	private void RefreshDirections()
	{
		float stickX = 0f, stickY = 0f, hatX = 0f, hatY = 0f;
		foreach (var pair in _stickX) stickX = Math.Abs(pair.Value) > Math.Abs(stickX) ? pair.Value : stickX;
		foreach (var pair in _stickY) stickY = Math.Abs(pair.Value) > Math.Abs(stickY) ? pair.Value : stickY;
		foreach (var pair in _hatX) hatX = Math.Abs(pair.Value) > Math.Abs(hatX) ? pair.Value : hatX;
		foreach (var pair in _hatY) hatY = Math.Abs(pair.Value) > Math.Abs(hatY) ? pair.Value : hatY;

		_dirLeft = _dpadBtnLeft || stickX < -StickDeadZone || hatX < -HatThreshold;
		_dirRight = _dpadBtnRight || stickX > StickDeadZone || hatX > HatThreshold;
		// Godot's screen-space Y: negative is up for both sticks and hats.
		_dirUp = _dpadBtnUp || stickY < -StickDeadZone || hatY < -HatThreshold;
		_dirDown = _dpadBtnDown || stickY > StickDeadZone || hatY > HatThreshold;
	}

	// Previous-frame state for edge synthesis in TakeSnapshot.
	private bool _prevConfirm;
	private bool _prevCancel;
	private bool _prevBacklog;
	private bool _prevReadSkip;
	private bool _prevUp;
	private bool _prevDown;
	private bool _prevLeft;
	private bool _prevRight;

	// Direction auto-repeat: keyboard arrows echo in Godot (holding ui_down
	// scrolls continuously through choices/backlog), so pad directions get
	// the equivalent behavior — an initial press edge, then repeat edges
	// after RepeatDelayFrames frames held and every RepeatIntervalFrames
	// thereafter. Choice rows are few (2-4 in the retail corpus) but the
	// backlog is long, where held-scroll matters. Tracked per direction.
	private const int RepeatDelayFrames = 24;   // ~400ms at 60fps
	private const int RepeatIntervalFrames = 6; // ~100ms at 60fps
	private int _upHeldFrames;
	private int _downHeldFrames;
	private int _leftHeldFrames;
	private int _rightHeldFrames;

	private static bool RepeatEdge(bool held, bool prevHeld, ref int heldFrames)
	{
		if (!held)
		{
			heldFrames = 0;
			return false;
		}
		if (!prevHeld)
		{
			heldFrames = 1;
			return true; // the initial press edge
		}
		heldFrames++;
		if (heldFrames >= RepeatDelayFrames
			&& (heldFrames - RepeatDelayFrames) % RepeatIntervalFrames == 0)
		{
			return true;
		}
		return false;
	}

	private bool GroupHeld(Group group) => _heldByGroup[group].Count > 0;

	/// <summary>
	/// Snapshot the pad state for one host frame. Edge fields are rising
	/// transitions against the previous snapshot — call exactly once per
	/// pump iteration, after all input events for the frame have been fed
	/// through HandleEvent. Godot's event delivery batches into the input
	/// pump before _Process, so the natural integration point is the top of
	/// the host's frame loop.
	/// </summary>
	public Snapshot TakeSnapshot()
	{
		bool confirm = GroupHeld(Group.Confirm);
		bool cancel = GroupHeld(Group.Cancel);
		bool backlog = GroupHeld(Group.Backlog);
		bool readSkip = GroupHeld(Group.ReadSkip);
		// Direction edges include auto-repeat while held (keyboard echo
		// parity): press edge immediately, then repeat after the delay.
		bool upEdge = RepeatEdge(_dirUp, _prevUp, ref _upHeldFrames);
		bool downEdge = RepeatEdge(_dirDown, _prevDown, ref _downHeldFrames);
		bool leftEdge = RepeatEdge(_dirLeft, _prevLeft, ref _leftHeldFrames);
		bool rightEdge = RepeatEdge(_dirRight, _prevRight, ref _rightHeldFrames);
		var snapshot = new Snapshot
		{
			ConfirmEdge = confirm && !_prevConfirm,
			CancelEdge = cancel && !_prevCancel,
			BacklogEdge = backlog && !_prevBacklog,
			CtrlSkipHeld = GroupHeld(Group.CtrlSkip),
			ReadSkipEdge = readSkip && !_prevReadSkip,
			UpEdge = upEdge,
			DownEdge = downEdge,
			LeftEdge = leftEdge,
			RightEdge = rightEdge,
			UpHeld = _dirUp,
			DownHeld = _dirDown,
			AnyActivity = confirm || cancel || backlog || readSkip || GroupHeld(Group.CtrlSkip)
				|| _dirUp || _dirDown || _dirLeft || _dirRight,
		};
		_prevConfirm = confirm;
		_prevCancel = cancel;
		_prevBacklog = backlog;
		_prevReadSkip = readSkip;
		_prevUp = _dirUp;
		_prevDown = _dirDown;
		_prevLeft = _dirLeft;
		_prevRight = _dirRight;
		return snapshot;
	}

	/// <summary>Frames the up direction has been continuously held — test
	/// surface for the repeat cadence.</summary>
	public int DebugUpHeldFrames => _upHeldFrames;

	/// <summary>
	/// Release all held state — host pause/background handling. Godot does
	/// not deliver key-up events for inputs released while the window was
	/// unfocused, so hosts must call this on focus loss exactly like the
	/// Android suite baseline releases pressed keys in onPause.
	/// </summary>
	public void ReleaseAll()
	{
		foreach (var pair in _heldByGroup)
		{
			pair.Value.Clear();
		}
		_dpadBtnUp = false;
		_dpadBtnDown = false;
		_dpadBtnLeft = false;
		_dpadBtnRight = false;
		_dirUp = false;
		_dirDown = false;
		_dirLeft = false;
		_dirRight = false;
		_stickX.Clear();
		_stickY.Clear();
		_hatX.Clear();
		_hatY.Clear();
		_prevConfirm = false;
		_prevCancel = false;
		_prevBacklog = false;
		_prevReadSkip = false;
		_prevUp = false;
		_prevDown = false;
		_prevLeft = false;
		_prevRight = false;
		_upHeldFrames = 0;
		_downHeldFrames = 0;
		_leftHeldFrames = 0;
		_rightHeldFrames = 0;
	}
}
