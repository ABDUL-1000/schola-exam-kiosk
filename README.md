# Schola Exam Kiosk

A lock-down app for lab PCs (Windows 10/11). It finds the school's **Schola Exam Centre** on the
network and shows the exam page full screen, so students can't leave it.

## Using it

1. Install on each lab PC (`Schola Exam Kiosk_x.y.z_x64-setup.exe`, installs for all users).
   WebView2 is built into Windows 11 and recent Windows 10; if a PC lacks it the installer
   fetches it, so that PC needs internet once.
2. Open the kiosk. It goes straight to the last exam centre it used, or searches the network
   (ports 8080–8083 on the PC's own subnet). If several centres answer, pick one; or type the
   address shown on the Exam Centre PC.
3. Students sign in with their exam number and PIN as usual.
4. **Invigilator exit:** press **Ctrl+Shift+F12** and type the exit code from the Exam Centre's
   Live tab. Then: close the kiosk, change exam centre, or go back to the exam.

## What it locks

- Full screen, no frame, always on top, not in the taskbar; it takes focus back if lost.
- Blocks the Windows key, Alt+Tab, Alt+Esc, Ctrl+Esc, Alt+F4, Alt+Space, Ctrl+Shift+Esc and the
  menu key.
- Hidden from screenshots and screen recording.
- Only shows the kiosk's own pages and the chosen exam centre; other links are refused. The exam
  page can't call into the app.
- The exam centre can require it ("Kiosk app only" on the Live tab).

Not possible for any app: blocking **Ctrl+Alt+Del** (Windows reserves it). If a student uses it,
the kiosk comes back and the exam page records "left the exam page", which shows in the live
view and the remark synced to Schola. For a tighter lab, use a standard (non-admin) Windows
account for students and disable Task Manager by group policy.

## Build

Needs Rust (`rustup`) and Visual Studio C++ Build Tools.

```bash
npm install
npm run build        # installer in src-tauri/target/release/bundle/nsis/
npm run dev          # run without installing
npm run icons        # regenerate icons from the Schola logo
```

- `src-tauri/src/lib.rs`: windows, navigation guard, commands (settings, network addresses,
  open centre, exit).
- `src-tauri/src/lockdown.rs`: keyboard hook and screen-capture block.
- `ui/setup.html`: finds the centre. `ui/exit.html`: the invigilator's exit box.
- Settings live in `%APPDATA%\ng.schola.examkiosk\kiosk.json` (centre address, school, salted
  hash of the exit code).
