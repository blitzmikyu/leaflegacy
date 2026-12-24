using Godot;
using System;
using System.Collections.Generic;

/// <summary>
/// Synthetic validation driver for the leaf-legacy gamepad translation
/// layer. Runs headlessly inside the Godot host (LL_GAMEPAD_SELFTEST=1):
/// feeds scripted InputEventJoypadButton/InputEventJoypadMotion sequences
/// through GamepadInput exactly as _Input would, snapshots per simulated
/// frame, and asserts the semantic mapping end-to-end. Writes a JSON
/// report and quits with exit code 0 (pass) or 2 (failure).
///
/// This validates everything except the kernel-to-Godot delivery path
/// itself: button groups (A/X/R2 confirm, Y/L1 backlog, R1/L2 ctrl-skip),
/// edge synthesis (exactly one edge per press, none per repeat-frame),
/// D-pad button directions, hat-axis directions (the 0075 surface), left
/// stick directions past the dead zone plus drift rejection below it, and
/// the multi-source merge (hat + stick + dpad never clearing each other).
/// Real-device confirmation of what Android/MuMu deliver remains the
/// packaging lane's device pass.
/// </summary>
public static class GamepadSelftest
{
	private sealed class FrameLog
	{
		public string Label = "";
		public GamepadInput.Snapshot Snapshot;
	}

	public static int Run(string outPath)
	{
		var failures = new List<string>();
		var frames = new List<FrameLog>();
		var pad = new GamepadInput();

		// Simulate one frame: feed events then take the snapshot.
		void Frame(string label, params InputEvent[] events)
		{
			foreach (InputEvent inputEvent in events)
			{
				pad.HandleEvent(inputEvent);
			}
			frames.Add(new FrameLog { Label = label, Snapshot = pad.TakeSnapshot() });
		}

		InputEventJoypadButton Button(JoyButton index, bool pressed) =>
			new() { ButtonIndex = index, Pressed = pressed, Device = 0 };
		InputEventJoypadMotion Axis(JoyAxis axis, float value) =>
			new() { Axis = axis, AxisValue = value, Device = 0 };
		InputEventJoypadMotion RawAxis(int axis, float value) =>
			new() { Axis = (JoyAxis)axis, AxisValue = value, Device = 0 };

		// --- 1. Confirm group: A press edge then release. ---
		Frame("idle-before");
		Frame("a-press", Button(JoyButton.A, true));
		Frame("a-held");           // no events: still held, NO second edge
		Frame("a-release", Button(JoyButton.A, false));
		Frame("idle-after-a");

		// --- 2. X is also confirm; overlapping A+X never double-edges and
		// releasing one keeps the group held (no spurious re-edge). ---
		Frame("x-press", Button(JoyButton.X, true));
		Frame("a-press-overlap", Button(JoyButton.A, true));
		Frame("x-release", Button(JoyButton.X, false));
		Frame("a-release-2", Button(JoyButton.A, false));

		// --- 3. R2 trigger axis confirm. ---
		Frame("r2-half", Axis(JoyAxis.TriggerRight, 0.6f));
		Frame("r2-held");
		Frame("r2-release", Axis(JoyAxis.TriggerRight, 0.0f));

		// --- 4. Cancel (B) edge. ---
		Frame("b-press", Button(JoyButton.B, true));
		Frame("b-held");
		Frame("b-release", Button(JoyButton.B, false));

		// --- 5. Backlog group: Y then L1, both produce edges separately. ---
		Frame("y-press", Button(JoyButton.Y, true));
		Frame("y-release", Button(JoyButton.Y, false));
		Frame("l1-press", Button(JoyButton.LeftShoulder, true));
		Frame("l1-release", Button(JoyButton.LeftShoulder, false));

		// --- 6. Ctrl-skip: R1 held across frames is a HELD input, no edges. ---
		Frame("r1-press", Button(JoyButton.RightShoulder, true));
		Frame("r1-held-1");
		Frame("r1-held-2");
		Frame("r1-release", Button(JoyButton.RightShoulder, false));
		// L2 trigger axis behaves identically.
		Frame("l2-half", Axis(JoyAxis.TriggerLeft, 0.7f));
		Frame("l2-release", Axis(JoyAxis.TriggerLeft, 0.1f));

		// --- 7. Read-skip toggle on Select: one edge per press. ---
		Frame("select-press", Button(JoyButton.Back, true));
		Frame("select-held");
		Frame("select-release", Button(JoyButton.Back, false));
		Frame("select-press-2", Button(JoyButton.Back, true));
		Frame("select-release-2", Button(JoyButton.Back, false));

		// --- 8. D-pad button directions (the Android keycode surface). ---
		Frame("dpad-up-press", Button(JoyButton.DpadUp, true));
		Frame("dpad-up-held");
		Frame("dpad-up-release", Button(JoyButton.DpadUp, false));
		Frame("dpad-down-press", Button(JoyButton.DpadDown, true));
		Frame("dpad-down-release", Button(JoyButton.DpadDown, false));

		// --- 9. Hat axes directions (the 0075 hat-translation surface):
		// Godot's standard mapping may deliver dpad state as digital
		// positions on out-of-range axes. ---
		Frame("hat-up", RawAxis(7, -1.0f));
		Frame("hat-up-held");
		Frame("hat-center", RawAxis(7, 0.0f));
		Frame("hat-left", RawAxis(6, -1.0f));
		Frame("hat-center-x", RawAxis(6, 0.0f));

		// --- 10. Left stick: past dead zone edges, sub-dead-zone drift ignored. ---
		Frame("stick-drift", Axis(JoyAxis.LeftY, -0.3f));
		Frame("stick-drift-more", Axis(JoyAxis.LeftX, 0.2f));
		Frame("stick-up", Axis(JoyAxis.LeftY, -0.8f));
		Frame("stick-up-held");
		Frame("stick-center", Axis(JoyAxis.LeftY, 0.0f));
		Frame("stick-drift-release", Axis(JoyAxis.LeftX, 0.0f));

		// --- 11. Start is consumed but never produces confirm. ---
		Frame("start-press", Button(JoyButton.Start, true));
		Frame("start-release", Button(JoyButton.Start, false));

		// --- 12. Direction auto-repeat: holding the D-pad re-edges after
		// the repeat delay (keyboard echo parity for backlog scrolling). ---
		Frame("rep-press", Button(JoyButton.DpadUp, true));
		for (int i = 2; i <= 23; i++)
		{
			Frame($"rep-hold-{i}");
		}
		Frame("rep-hold-24"); // first repeat edge lands here (delay 24)
		for (int i = 25; i <= 29; i++)
		{
			Frame($"rep-hold-{i}");
		}
		Frame("rep-hold-30"); // second repeat edge (interval 6)
		Frame("rep-release", Button(JoyButton.DpadUp, false));
		Frame("rep-after-release");

		// --- Assertions ---
		var byLabel = new Dictionary<string, GamepadInput.Snapshot>();
		foreach (FrameLog frame in frames)
		{
			byLabel[frame.Label] = frame.Snapshot;
		}
		void Check(bool condition, string message)
		{
			if (!condition)
			{
				failures.Add(message);
			}
		}

		// Confirm group.
		Check(!byLabel["idle-before"].ConfirmEdge, "idle frame produced a confirm edge");
		Check(byLabel["a-press"].ConfirmEdge, "A press did not produce a confirm edge");
		Check(!byLabel["a-held"].ConfirmEdge, "held A produced a repeat confirm edge");
		Check(!byLabel["a-release"].ConfirmEdge, "A release produced a confirm edge");
		Check(!byLabel["idle-after-a"].ConfirmEdge, "post-release idle produced a confirm edge");
		Check(byLabel["x-press"].ConfirmEdge, "X press did not produce a confirm edge");
		Check(!byLabel["a-press-overlap"].ConfirmEdge, "overlapping A while X held re-edged confirm");
		Check(!byLabel["x-release"].ConfirmEdge, "X release while A held produced an edge");
		Check(byLabel["r2-half"].ConfirmEdge, "R2 trigger past half did not confirm");
		Check(!byLabel["r2-held"].ConfirmEdge, "held R2 re-edged confirm");
		Check(!byLabel["r2-release"].ConfirmEdge, "R2 release produced a confirm edge");

		// Cancel.
		Check(byLabel["b-press"].CancelEdge, "B press did not produce a cancel edge");
		Check(!byLabel["b-held"].CancelEdge, "held B re-edged cancel");
		Check(!byLabel["b-release"].CancelEdge, "B release produced a cancel edge");

		// Backlog.
		Check(byLabel["y-press"].BacklogEdge, "Y press did not produce a backlog edge");
		Check(!byLabel["y-release"].BacklogEdge, "Y release produced a backlog edge");
		Check(byLabel["l1-press"].BacklogEdge, "L1 press did not produce a backlog edge");

		// Ctrl-skip held semantics.
		Check(byLabel["r1-press"].CtrlSkipHeld, "R1 press not reflected in ctrl-skip held");
		Check(byLabel["r1-held-1"].CtrlSkipHeld, "R1 ctrl-skip dropped while held");
		Check(byLabel["r1-held-2"].CtrlSkipHeld, "R1 ctrl-skip dropped on second held frame");
		Check(!byLabel["r1-release"].CtrlSkipHeld, "ctrl-skip stuck after R1 release");
		Check(byLabel["l2-half"].CtrlSkipHeld, "L2 trigger past half not ctrl-skip");
		Check(!byLabel["l2-release"].CtrlSkipHeld, "ctrl-skip stuck after L2 release");

		// Read-skip toggle edges.
		Check(byLabel["select-press"].ReadSkipEdge, "Select press did not toggle read-skip edge");
		Check(!byLabel["select-held"].ReadSkipEdge, "held Select re-edged read-skip");
		Check(!byLabel["select-release"].ReadSkipEdge, "Select release produced a read-skip edge");
		Check(byLabel["select-press-2"].ReadSkipEdge, "second Select press did not re-edge read-skip");

		// D-pad directions.
		Check(byLabel["dpad-up-press"].UpEdge, "dpad up press did not edge");
		Check(!byLabel["dpad-up-held"].UpEdge, "held dpad up re-edged");
		Check(byLabel["dpad-up-held"].UpHeld, "dpad up not held while pressed");
		Check(!byLabel["dpad-up-release"].UpHeld, "dpad up stuck after release");
		Check(byLabel["dpad-down-press"].DownEdge, "dpad down press did not edge");
		// Directions never leak into confirm.
		Check(!byLabel["dpad-up-press"].ConfirmEdge, "dpad input leaked into confirm");

		// Hat axes.
		Check(byLabel["hat-up"].UpEdge, "hat up did not edge");
		Check(!byLabel["hat-up-held"].UpEdge, "held hat re-edged");
		Check(!byLabel["hat-center"].UpHeld, "hat direction stuck at center");
		Check(byLabel["hat-left"].LeftEdge, "hat left did not edge");
		Check(!byLabel["hat-center-x"].LeftEdge && !byLabel["hat-center-x"].UpHeld, "hat state stuck after centering");

		// Stick.
		Check(!byLabel["stick-drift"].UpEdge && !byLabel["stick-drift"].UpHeld, "sub-deadzone drift produced up state");
		Check(!byLabel["stick-drift-more"].RightEdge && !byLabel["stick-drift-more"].LeftEdge, "sub-deadzone x drift produced direction");
		Check(byLabel["stick-up"].UpEdge, "stick past deadzone did not edge up");
		Check(!byLabel["stick-up-held"].UpEdge, "held stick re-edged");
		Check(byLabel["stick-up-held"].UpHeld, "stick up not held");
		Check(!byLabel["stick-center"].UpHeld, "stick up stuck after centering");

		// Start placeholder.
		Check(!byLabel["start-press"].ConfirmEdge, "Start leaked into confirm");
		Check(!byLabel["start-press"].CancelEdge, "Start leaked into cancel");
		Check(!byLabel["start-press"].AnyActivity, "Start press should be invisible to activity");

		// Direction auto-repeat cadence: initial edge on the press frame, no
		// edges through the hold delay, first repeat at frame 24, second at 30.
		Check(byLabel["rep-press"].UpEdge, "repeat sequence: initial press did not edge");
		Check(!byLabel["rep-hold-2"].UpEdge, "repeat fired too early (frame 2)");
		Check(!byLabel["rep-hold-23"].UpEdge, "repeat fired too early (frame 23)");
		Check(byLabel["rep-hold-24"].UpEdge, "first repeat edge missing at frame 24");
		Check(!byLabel["rep-hold-25"].UpEdge, "repeat re-edged one frame after the first repeat");
		Check(!byLabel["rep-hold-29"].UpEdge, "repeat fired off-cadence (frame 29)");
		Check(byLabel["rep-hold-30"].UpEdge, "second repeat edge missing at frame 30");
		Check(!byLabel["rep-release"].UpEdge, "release produced a repeat edge");
		Check(!byLabel["rep-after-release"].UpEdge, "post-release frame produced an edge");

		// No cross-contamination: a pure confirm frame carries no directions.
		Check(!byLabel["a-press"].UpEdge && !byLabel["a-press"].DownEdge, "confirm press contaminated directions");

		// Serialize the report.
		var rows = new List<Dictionary<string, object>>();
		foreach (FrameLog frame in frames)
		{
			rows.Add(new Dictionary<string, object>
			{
				["label"] = frame.Label,
				["confirm_edge"] = frame.Snapshot.ConfirmEdge,
				["cancel_edge"] = frame.Snapshot.CancelEdge,
				["backlog_edge"] = frame.Snapshot.BacklogEdge,
				["ctrl_skip_held"] = frame.Snapshot.CtrlSkipHeld,
				["read_skip_edge"] = frame.Snapshot.ReadSkipEdge,
				["up_edge"] = frame.Snapshot.UpEdge,
				["down_edge"] = frame.Snapshot.DownEdge,
				["left_edge"] = frame.Snapshot.LeftEdge,
				["right_edge"] = frame.Snapshot.RightEdge,
				["up_held"] = frame.Snapshot.UpHeld,
				["down_held"] = frame.Snapshot.DownHeld,
			});
		}
		var report = new Dictionary<string, object>
		{
			["outcome"] = failures.Count == 0 ? "pass" : "fail",
			["checks_failed"] = failures,
			["frames"] = rows,
			["mapping"] = new Dictionary<string, string>
			{
				["confirm"] = "A / X / R2 (trigger past 0.5)",
				["cancel"] = "B",
				["backlog"] = "Y / L1",
				["ctrl_skip"] = "R1 / L2 (held)",
				["read_skip_toggle"] = "Select",
				["directions"] = "D-pad buttons OR hat axes OR left stick (dead zone 0.45)",
				["start"] = "consumed, unbound (system-UI lane)",
			},
		};
		string json = System.Text.Json.JsonSerializer.Serialize(report,
			new System.Text.Json.JsonSerializerOptions { WriteIndented = true });
		System.IO.File.WriteAllText(outPath, json);
		if (failures.Count == 0)
		{
			GD.Print("gamepad selftest: PASS");
			return 0;
		}
		GD.PrintErr($"gamepad selftest: FAIL ({failures.Count} checks)");
		foreach (string failure in failures)
		{
			GD.PrintErr("  " + failure);
		}
		return 2;
	}
}
