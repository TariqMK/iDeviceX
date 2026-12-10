![iDeviceX. Back up, browse and manage your iPhone.](assets/banner.png)

Back up, browse and manage your iPhone or iPad from a Windows, Mac or Linux computer. Works offline. No tracking.

**Contents:** [What it does](#what-it-does) · [Privacy](#privacy) · [Download](#download) · [How to use](#how-to-use) · [For developers](#for-developers) · [Licence](#licence)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/overview-dark.png">
  <img src="assets/screenshots/overview-light.png" alt="iDeviceX with an iPhone connected: the device list in the sidebar, storage use, battery health and the device's details" width="840">
</picture>

## What it does

iDeviceX is a free, open-source device manager. Connect your iPhone or iPad with a USB cable, and everything below works from your computer.

### Backups that keep earlier versions

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/backups-dark.png">
  <img src="assets/screenshots/backups-light.png" alt="The Backups page listing the latest backup and two earlier versions of an iPhone, and a backup of an iPad, with their dates and sizes" width="840">
</picture>

Each backup is kept as its own version, so you can go back to last week's copy as well as today's. Unchanged files are shared between versions, so extra versions take little space. Restore and delete never change any other version. Keep each device's backups in its own folder, such as an external drive, and export a copy of any backup as a folder or a single .zip file.

### Look inside any backup

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/messages-dark.png">
  <img src="assets/screenshots/messages-light.png" alt="A backup open on the Messages tab: a list of conversations and one conversation with its messages and a photo attachment" width="840">
</picture>

Open a backup, including ones made by Finder, iTunes or Apple Devices, and browse the files inside. Encrypted backups open with their password. Copy out just the files you need; the backup itself never changes.

Read your messages, WhatsApp chats and contacts straight from a backup. Save conversations as a web page or spreadsheet with their photos and attachments, and save contacts as a vCard or spreadsheet.

### Your files, both ways

Copy files and folders between your computer and the device, or drag them into the window. Create, rename and delete folders, and undo the last rename or delete.

### Photos and videos

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/photos-dark.png">
  <img src="assets/screenshots/photos-light.png" alt="The Photos tab: photos and videos grouped by month, with the album menu, the HEIC conversion menu and the Export button" width="840">
</picture>

See every photo and video grouped by month or by album, select the ones you want, and copy them to your computer. Convert HEIC photos to JPEG or PNG as they are copied.

### Apps

See installed apps with their version and size. Install an app from an `.ipa` file, or remove one.

### Device health

See storage use, battery charge, battery health and charge cycles, and the device's model, serial number and iOS version. Export it all as a text file.

### Tools

Watch the device's live log, export crash reports and the pairing record, and restart or shut down the device. Keep an exported pairing record private: anyone who has it can read data from the unlocked device.

## Privacy

- Everything works offline. No accounts, no tracking, no adverts.
- When you select the version number, the app asks GitHub (api.github.com) for the latest release. It sends nothing else and nothing is downloaded. This is the only time the app goes online.
- **Report a Problem** opens a page on GitHub in your browser. Nothing is sent until you submit it there.
- The app keeps a log file, `iDeviceX.log`, in the `iDeviceX-data` folder. It records what the app does and any errors, including file names, to help fix problems. It never leaves your computer unless you send it. To find it, select **View Logs** in Settings.
- Your backups, settings and exports stay on your computer, in folders you choose.
- A backup password is saved only if you tick **Remember the password**, and then only in your system's password store (Keychain on macOS, Credential Manager on Windows, the Secret Service on Linux). Otherwise it is used only while the backup is open.
- The app talks only to your iPhone or iPad, over the USB cable or your own Wi-Fi network.

## Download

1. Open the [Releases page](https://github.com/TariqMK/iDeviceX/releases).
2. Download the file for your computer:
   - Windows: `iDeviceX-vX.Y.Z-windows-x64.exe`. Run it; there is nothing to install.
   - macOS: `iDeviceX-vX.Y.Z-macos-arm64.zip`. Open it, then move **iDeviceX** to a folder such as Applications.
   - Linux: `iDeviceX-vX.Y.Z-linux-x64.tar.gz`. Unpack it and run `iDeviceX.AppImage`.
3. The app keeps its settings and backups in an `iDeviceX-data` folder next to it. Put the app in a folder you can write to, such as Documents or Applications.

No release is published yet. Until the first one, you can build the app yourself (see [For developers](#for-developers)).

The app runs on:

- Windows 10 or later (64-bit)
- macOS on Apple silicon (M1 or later)
- Linux (64-bit), with the `usbmuxd` package installed. Ubuntu 24.04 and later also need `libfuse2t64` to run an AppImage.

> [!IMPORTANT]
> On Windows, install Apple's **Apple Devices** app from the Microsoft Store, or iTunes, before you connect a device. It adds the driver that lets your computer see an iPhone or iPad. iDeviceX does not include it.

### Opening on macOS

iDeviceX isn't notarised by Apple, so macOS shows a warning the first time you open it. This is expected and doesn't mean the app is harmful.

1. Open iDeviceX and click **Done** on the warning.
2. Open **System Settings → Privacy & Security**, scroll down to the message saying "iDeviceX" was blocked, and click **Open Anyway**.
3. Enter your password, then click **Open** on the next prompt. You only need to do this once.

<details>
<summary>If you use Terminal</summary>

You can run this instead:

    xattr -dr com.apple.quarantine "/Applications/iDeviceX.app"

</details>

### Removing it

1. In iDeviceX, open each device, select **Tools**, then **Unpair device**. This removes the pairing from your computer.
2. Delete the app.
3. Delete the `iDeviceX-data` folder next to the app. It holds your settings, the log file and, unless you chose another folder, your backups.

If you saved backup passwords, select **Forget it** on each device's **Backup** tab before you delete the app. Or remove the entries named `iDeviceX backup password` from your system's password store.

> [!NOTE]
> On macOS, the system's web view also keeps two small folders: `~/Library/WebKit/io.github.tariqmk.idevicex` and `~/Library/Caches/io.github.tariqmk.idevicex`. Delete them too to leave nothing behind.

## How to use

### Pair a device

1. Connect the iPhone or iPad with a USB cable. It appears under **Devices** in the sidebar.
2. Unlock the device.
3. Select the device, then select **Pair**.
4. On the device, tap **Trust**, then enter the passcode.

### Back up a device

1. Select the device, then select **Backup**.
2. Select **Back up now**.
3. Wait for the progress bar to finish. Select **Cancel** to stop; the earlier versions stay as they were.

To protect your backups with a password, select **Turn on** next to **Encryption**. Tick **Remember the password** to save it in your system's password store, so you don't have to type it to open or restore a backup. Select **Forget it** to remove it.

To change the password, select **Change password**. Backups already made keep the password they were made with.

> [!WARNING]
> Keep the backup password somewhere safe. Without it, an encrypted backup cannot be restored.

### Restore a backup

1. Select **Backups** in the sidebar, or the **Backup** tab of a device.
2. Find the version you want, then select **Restore**.
3. Choose the device to restore to and confirm. If you saved the password, leave the password field empty.

> [!IMPORTANT]
> Turn off **Find My** on the device before you restore. The device refuses the restore while it is on.

### Open a backup

1. Select **Backups** in the sidebar.
2. Find the backup, then select **Open**.
3. If the backup is encrypted, enter its password and select **Unlock**. This takes a few seconds.
4. Double-click folders to look inside. App folders are under **Apps**.
5. Select the files or folders you want, then select **Copy to computer** and choose a folder.

Backups from iOS 10.2 and later can be opened.

### Save messages, WhatsApp chats and contacts

> [!NOTE]
> iOS does not let a computer read messages or chats from a connected device. They come from a backup. Back up the device first.

1. Open a backup, then select **Messages**, **WhatsApp** or **Contacts**. These tabs appear when the backup holds them.
2. For messages or WhatsApp chats, select a conversation to read it. Select **Export conversation** or **Export all**, tick **Web page (HTML)**, **Spreadsheet (CSV)** and **Include attachments** as you like, then select **Choose folder…**.
3. For contacts, select **Export vCard** or **Export CSV** and choose where to save the file.

Each export goes into a new folder ("Messages - <device>" or "WhatsApp - <device>"), with one folder per conversation. Nothing is overwritten.

WhatsApp chats include photos, videos, voice messages, documents and stickers when the backup holds them. Shared contacts and locations are shown as text. Group events and Status updates are left out.

> [!NOTE]
> If a backup holds WhatsApp and WhatsApp Business, only WhatsApp is shown.

### Export a copy of a backup

1. Select **Backups** in the sidebar, or the **Backup** tab of a device.
2. Find the backup, then select the export button (the box icon).
3. Leave **Save as one .zip file** ticked, or untick it for a folder. Select **Choose folder…** and pick where to save it.

The copy holds the backup folder itself, so Finder, iTunes, Apple Devices or iDeviceX can use it again. The backup you copied is not changed.

### Copy files

1. Select the device, then select **Files**.
2. Choose **Media**, or an app that shares files, from the location menu.
3. To copy to the computer: select the items, then select **Copy to computer**.
4. To copy to the device: select **Add files** or **Add folder**, or drag files into the window.

Nothing on your computer or the device is overwritten. A file with the same name is saved as a copy, for example `photo (2).jpg`.

### Export photos

1. Select the device, then select **Photos**.
2. To see one album, choose it from the menu that shows **All photos**.
3. Select the photos and videos you want, or **Select all**.
4. To convert HEIC photos, choose **HEIC to JPEG** or **HEIC to PNG** next to **Export**.
5. Select **Export** and choose a folder.

HEIC conversion uses the converter already on your computer:

- macOS: built in.
- Windows: needs the **HEIF Image Extensions** and **HEVC Video Extensions** from the Microsoft Store. Many PCs already have them.
- Linux: needs libheif's tools, for example `sudo apt install libheif-examples`. Without them the option is greyed out.

A photo that cannot be converted is kept as HEIC. Photos on the device are never changed.

### Change where backups are kept

1. Select **Settings** in the sidebar.
2. Next to **Backup folder**, select **Change…** and choose a folder. An external drive works.
3. Select **Use default** to go back to the `iDeviceX-data` folder.

To keep one device's backups somewhere else, open the device, select **Backup**, then **Change…** under **Back up now**. Select **Use main folder** to go back.

Backups already saved in a folder you stop using stay where they are, and they still appear in the list.

### Check for updates

1. Select the version number next to **iDeviceX** at the top of the sidebar.
2. If a newer version is out, select **Open release page** and download it as in [Download](#download).

The app never checks by itself. When a newer version is found, the version number turns teal until you close the app.

### Report a problem

1. Select **Settings** in the sidebar, then **Report a Problem…**. On macOS it's also in the **Help** menu.
2. Your browser opens a bug report on GitHub with your iDeviceX version and system filled in. Describe what happened and how to make it happen again.
3. To attach the log file, select **View Logs** in Settings. It shows `iDeviceX.log` in your file manager, and you can drag it into the report.

You need a free GitHub account to send a report. To suggest a new feature, [share an idea](https://github.com/TariqMK/iDeviceX/issues/new?template=idea.yml).

## For developers

Building the app yourself or changing it? Everything you need is below.

<details>
<summary><strong>Run from source</strong></summary>

You need:

- Rust (stable), with cargo
- Node.js (LTS), with npm
- The system packages Tauri 2 needs. On Linux: WebKitGTK 4.1 and GTK 3. See the Tauri prerequisites guide.

Then:

1. Install the packages:

       npm install

2. Run the app in development mode:

       npx tauri dev

3. Build a release copy:

       npx tauri build

The built app is in `src-tauri/target/release/bundle/`.

A copy run from source or built on your own computer shows the version `v0.0.0-dev`. Only the release workflow sets a real version.

</details>

<details>
<summary><strong>Run the tests</strong></summary>

    cd src-tauri
    cargo test
    cargo clippy --all-targets
    cd ..
    npm run check

The built app also checks itself without opening a window:

    ./idevicex --self-test

It prints the version and exits with 0 when all checks pass.

To check that the update check reaches GitHub (needs the internet):

    cargo test --lib live -- --ignored

To try the app without an iPhone, write a demo encrypted backup with made-up data into a backup folder. Its password is `demo-password`.

    cd src-tauri
    IDEVICEX_DEMO_DIR="<backup folder>" cargo test --lib write_demo_backup -- --ignored

</details>

<details>
<summary><strong>Retake the screenshots</strong></summary>

    node assets/make_screenshots.mjs

It builds the interface, opens it in Playwright's Chromium with the made-up sample data in `assets/screenshot-mock.js`, and saves each view in light and dark to `assets/screenshots/`. If Playwright's browser isn't installed yet, run `npx playwright install chromium` first.

</details>

<details>
<summary><strong>Creating a release</strong></summary>

Releases are built by GitHub Actions, in `.github/workflows/release.yml`. It needs no secrets.

1. On GitHub, open **Actions**, then **Release**, then **Run workflow**.
2. Under **Use workflow from**, pick `main`.
3. Choose the **Release type**:
   - **draft**: a draft release only you can see. Publish it on GitHub when it's ready.
   - **public**: a published release that everyone can download.
   - **test**: builds and checks all three systems and attaches the files to the run only. No version, tag or release. Use it for the first run of a new or changed workflow.
4. Choose the **Version increment**: **patch** (1.2.3 to 1.2.4), **minor** (1.2.3 to 1.3.0) or **major** (1.2.3 to 2.0.0).

The workflow runs the tests, works out the next version from the existing tags and releases (drafts included), builds for Windows x64, macOS on Apple silicon and Linux x64, starts each build with `--self-test`, and only then tags the built commit and creates the release, titled `iDeviceX vX.Y.Z`. The version goes into `src-tauri/Cargo.toml` on the build machine only; nothing is committed. The licence notices of every bundled library are collected into the build by `scripts/licenses.mjs`, and shown under **Settings > Licences**.

Branch builds: pick any other branch under **Use workflow from** to build a test version of it. It gets a version such as `v1.5.0-new-sync.1`: the next version, the branch name and a build number. **draft** makes a draft release and **public** a pre-release, which anyone can see but is never offered as the latest release or by the update check. When the work is ready, merge the branch into `main` and release from there.

The macOS app is not signed or notarised, so users see the warning in [Opening on macOS](#opening-on-macos).

</details>

<details>
<summary><strong>How it works</strong></summary>

iDeviceX is a Tauri 2 app. The Rust core does all device, backup and file work. The window is a Svelte + TypeScript page shown in the system web view.

```mermaid
flowchart LR
    UI["Window<br/>Svelte + TypeScript"] -- commands --> Core["Rust core<br/>src-tauri/src"]
    Core -- progress events --> UI
    Core --> Lib["idevice crate"]
    Lib --> Mux["usbmuxd<br/>system service"]
    Mux -- USB or Wi-Fi --> Device["iPhone or iPad"]
    Core --> Data["iDeviceX-data<br/>settings, backups, undo copies"]
```

- `device.rs`: finding, pairing and reading devices.
- `files.rs`: file transfer, rename, delete and undo, photos and albums.
- `heic.rs`: HEIC to JPEG or PNG with the system's own converter.
- `secrets.rs`: saved backup passwords in the system's password store.
- `backup.rs`: backups, versions, restore and export.
- `backupread.rs`: opening and unlocking backups, and copying files out of them.
- `backupdata.rs`: messages and contacts from backups, and their exports.
- `whatsapp.rs`: WhatsApp chats from backups, shown and exported like messages.
- `apps.rs`, `tools.rs`: apps, console and crash reports.
- `appdata.rs`: the portable data folder and settings.
- `applog.rs`: the log file, `iDeviceX.log`, which trims itself and shows the home folder as `~`.
- `update.rs`: the update check and the Report a Problem link.
- `ops.rs`: progress and Cancel for long tasks.

Safety rules in the code:

- Each backup version is a set of hard links. Before a file is written, its link is removed, so other versions never change.
- Restore works on a linked copy of the backup, never on the original.
- An encrypted backup is decrypted in memory only. Nothing decrypted is written to disk except files you copy out.
- Before a file on the device is deleted, a copy is saved so **Undo** can put it back.
- Files deleted on the computer go to the Trash or Recycle Bin.
- The Photos library folders on the device (`DCIM`, `PhotoData`) are read-only.

</details>

## Licence

iDeviceX is free software under the [GNU General Public License v3.0 or later](LICENSE).

iDeviceX is not affiliated with or endorsed by Apple Inc. or DigiDNA. iPhone and iPad are trademarks of Apple Inc.
