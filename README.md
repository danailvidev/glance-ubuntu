<h1 align="center">
  <img src="docs/glance-ubuntu.png" width="100%" alt="Glance for Ubuntu — Look straight. Turn slightly. Unlock. The calibration screen shows a blurred camera preview and a ring tracking the current pose." />
</h1>

<p align="center">
  <a href="#install"><strong>Install</strong></a> ·
  <a href="#guided-camera-setup">Camera setup</a> ·
  <a href="#under-the-hood">Under the hood</a> ·
  <a href="#development">Contribute</a>
</p>

**Face unlock for your GNOME desktop, using an ordinary webcam.** Reveal the password prompt, look at the camera and turn your head slightly. Glance runs the match on your computer. Press <kbd>Esc</kbd> to cancel, or use your password as usual.

Inspired by [Glance for macOS](https://github.com/jonnyoo/glance), created by [Jonathan Zhou (@jonnyoo)](https://github.com/jonnyoo). This Ubuntu implementation is independent.

> [!WARNING]
> This is an experimental convenience feature. A head turn is not reliable proof of liveness. A moving photo, video replay, lookalike or injected camera feed could unlock your desktop. Keep face unlock disabled on sensitive devices.

## Under the hood

| Component | How it works |
| :--- | :--- |
| [GNOME Shell extension](extension/prompt.js) | Detects when the unlock form is visible. The background camera stays off on the black screen and the clock. |
| [Rust + OpenCV](src/vision.rs) | YuNet detects a face. SFace checks the match across three straight frames and three turned frames. |
| [Encrypted enrollment](src/vault.rs) | Glance saves an encrypted face template, not photos. GNOME Keyring holds the key separately. |
| [Session checks](src/desktop.rs) | Glance checks the active local session and the same prompt again before requesting an unlock. It never reads your password or changes PAM. |

**First login after reboot still requires your password.** Glance starts after you sign in and only unlocks an existing session.

## Requirements

- Ubuntu 26.04 LTS (x86-64), GNOME Shell 50 on Wayland, user extensions enabled, GJS, systemd and GNOME Keyring. The unlock prompt integration uses GNOME 50 internal UI properties; other Shell versions are not supported.
- A V4L2 color webcam that supports MJPEG at 640 × 480 and 30 fps.
- GUI build dependencies: `libcairo2-dev`, `pkg-config` and the SDL2 runtime (`libsdl2-2.0-0`).
- Recent stable Rust and Cargo, a C++ compiler, libclang 21, Git, curl, `apt-get` and `dpkg-deb`. The build scripts use Ubuntu-specific package names and library paths.

## Install

```bash
git clone https://github.com/danailvidev/glance-ubuntu.git
cd glance-ubuntu
ls -l /dev/v4l/by-path/
```

**Check the camera path before building.** The `DEVICE` constant in [src/vision.rs](src/vision.rs) points to the original test laptop's color camera. If your path differs, set it to the capture device for your webcam, preferably a stable `/dev/v4l/by-path/` link rather than a numbered `/dev/video*` device.

Run the installer from an unlocked GNOME terminal as your regular user, without `sudo`:

```bash
bash setup.sh
```

The installer extracts Ubuntu's OpenCV libraries locally, downloads YuNet and SFace from [OpenCV Zoo](https://github.com/opencv/opencv_zoo), verifies their SHA-256 checksums, and builds and tests Glance. It installs the app under `~/.local`, enables the Glance Unlock Prompt extension and enables the `glance.service` user unit. **Log out and sign back in once** after installing or updating the extension. Until the extension is loaded, the service stays idle. `glance doctor` should report `GNOME prompt bridge connected`. Run the same script again after updating the source or camera path.

## First use

1. Run `~/.local/bin/glance enroll` in an unlocked terminal, alone. Press Enter, look straight, then turn slightly when prompted. Enrollment refuses to replace an existing template. Until enrollment completes, the service waits without starting the camera.
2. `glance doctor` verifies the installed template; `glance check` tests your face and motion without unlocking. Use the full path if `~/.local/bin` is not on PATH.
3. Cover the camera and lock with Super+L. The camera should stay off on black or clock screens. Wake the screen and reveal the password form. As soon as that form appears, one scan starts without a typed character or idle delay. With the lens covered the desktop should stay locked. Press Escape to dismiss the form and cancel the scan. Reveal it again with the lens uncovered, look straight, then turn slightly. Use your password if needed.
4. Log out and back in normally. Check `systemctl --user status glance` and `glance doctor`; repeat the lock test without re-enrolling.

## Guided camera setup

After enrollment, open **Glance** from Ubuntu’s app menu or run `glance ui`. Click **Open camera** for a mirrored preview. The circle follows your face. Amber means detected but not matched; green means the current frame matches. Adjust lighting and position before starting. The preview closes after 60 seconds. Each verification or pose stage has a 30-second limit. A verification sequence must still finish within six seconds. Look straight, then turn slightly when prompted. Follow the three pose prompts and final check, then click **Save calibration**. Esc cancels before saving. No camera frames are written to disk.

Use `glance check-ui` for a visual check without saving or unlocking. Both windows require an unlocked desktop and an existing enrollment. The background service and terminal commands still work without opening a window.

## Improve matching during head turns

Run `glance calibrate` from an unlocked terminal after enrollment. It first verifies your original face and turn. Follow the prompts: look straight, turn slightly in either direction, then turn the other way. Keep both eyes visible. Each pose needs eight consistent samples at least 200 ms apart, all matching your original enrollment. Each stage has a 15-second limit. Complete a final live check to save the encrypted calibration. Ctrl+C cancels the capture.

`glance doctor` reports `multi-angle` once saved. The service picks it up on the next scan. The original template stays intact. During verification the original and a pose-specific template can each satisfy the same identity threshold. Side templates are only used after the straight stage. Three consecutive straight and three consecutive turned matches are still required; an identity mismatch resets the sequence. Additional references may change false acceptance rates. This is not spoof protection.

Calibration is stored at `~/.local/share/glance/angles.v1`, encrypted with a fresh nonce and bound to the original enrollment. To revert, stop Glance, remove only `angles.v1` and start Glance again. Remove this file too if deliberately forgetting your original enrollment.

## Unlock prompt and service controls

The extension reports an opaque ID for each visible GNOME session unlock prompt over the session bus. It never reads input or password text. The service checks the prompt while scanning and again before requesting unlock. No bridge or no visible prompt means no background scan. Transient camera setup errors get up to two retries within the scan window. For a fresh attempt, dismiss and reopen the prompt. Login after reboot stays password-only; this does not change GDM or PAM.

- Check the extension: `gnome-extensions info glance-prompt@glance-ubuntu.local`. To pause the bridge, disable it in Extensions. Only one `run` or `watch` process can run per user.
- Test the bridge without the camera: `bash tests/bridge.sh`.

- Logs: `journalctl --user -u glance -f`
- Pause: `systemctl --user stop glance`; to remain off after login use `systemctl --user disable --now glance`.
- Enable: `systemctl --user enable --now glance`. Crashes restart with backoff. The daemon never enrolls.
- Dry run: stop the service first, then `glance watch`. Unlock with your password to inspect the result. `glance run` is the foreground equivalent of the normal service.

## Storage and recovery

Enrollment averages six consistent normalized SFace vectors at least 200 ms apart, then verifies a head turn. The original 128-float template encrypted with XChaCha20-Poly1305 is saved (`~/.local/share/glance/face.v1`, mode 0600). The random 256-bit key is stored separately through Secret Service in GNOME Keyring (`org.glance.Ubuntu`, account `face-v1`). Camera images are processed in memory. Apps running as your user may have access to unlocked keyring items. Keep the keyring password protected.

Missing keys, invalid templates and mismatches never authorize unlock. If the keyring is locked, unlock it and restart the service. To deliberately forget your enrollment, stop the service, remove only that template and the matching Glance entry in Passwords and Keys, then run `glance enroll` and restart the service. Do not remove the whole keyring.

## Development

Want to help test another webcam? [Open an issue](https://github.com/danailvidev/glance-ubuntu/issues/new) with the webcam model, Ubuntu and GNOME versions, and whether the LED came on when the password form appeared. Leave out face images, enrollment files, serial numbers and unredacted logs.

To work on the unlock flow, start with the [prompt visibility tests](tests/prompt.js) and the [Rust session checks](src/desktop.rs). After provisioning the build dependencies, run:

```bash
bash tests/bridge.sh
bash build.sh fmt --check
bash build.sh test --locked --release
```

For the integration suite use `SAMPLES=/path/to/fixtures bash build.sh test --release -- --include-ignored` from an unlocked desktop. Provide `glance-a.jpg` and `glance-b.jpg` of one person and `glance-c.jpg` of another. The suite uses a temporary test credential and verifies recovery in a child process. It never requests a desktop unlock.
