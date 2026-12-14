![iDeviceX. Back up, browse and manage your iPhone or iPad.](assets/banner.png)

Back up, browse and manage your iPhone or iPad from a Windows, Mac or Linux computer. Works offline. No tracking.

> [!WARNING]
> iDeviceX makes working backups, but don't make it your only backup. Keep at least one other copy of what matters, for example in iCloud, Finder or the Apple Devices app, or another program. See [Disclaimer](#disclaimer).

**Contents:** [What it does](#what-it-does) · [Privacy](#privacy) · [Download](#download) · [How to use](#how-to-use) · [For developers](#for-developers) · [Disclaimer](#disclaimer) · [Licence](#licence)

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

Each backup is kept as its own version, so you can go back to last week's copy as well as today's. Unchanged files are shared between versions, so extra versions take little space. Restore and delete never change any other version. Compare two versions to see which photos, messages, contacts or apps were added or removed, and get a deleted photo back from an older version. Keep-rules can thin out old versions so the folder doesn't keep growing. Restore a whole backup, or put back only some data, such as contacts or notes, and keep everything else on the device as it is. Keep each device's backups in its own folder, such as an external drive, and export a copy of any backup as a folder or a single .zip file.

### Look inside any backup

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/messages-dark.png">
  <img src="assets/screenshots/messages-light.png" alt="A backup open on the Messages tab: a list of conversations and one conversation with its messages and a photo attachment" width="840">
</picture>

Open a backup, including ones made by Finder, iTunes or Apple Devices, and browse the files inside. Encrypted backups open with their password. Copy out just the files you need; the backup itself never changes.

Read your messages, WhatsApp chats, contacts, calendars, reminders, notes, call history, voicemail, voice memos, Safari history and Health data straight from a backup. Save conversations and notes as a web page, PDF or spreadsheet, contacts as a vCard, calendars and reminders as an iCal file, Health data as a spreadsheet, and voicemail and voice memos as audio files. Export everything at once, for all dates or a date range.

### Your files, both ways

Copy files and folders between your computer and the device, or drag them into the window. Create, rename and delete folders, and undo the last rename or delete.

### Photos and videos

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/screenshots/photos-dark.png">
  <img src="assets/screenshots/photos-light.png" alt="The Photos tab: photos and videos grouped by month, with the album menu, the HEIC conversion menu and the Export button" width="840">
</picture>

See every photo and video grouped by month or by album, select the ones you want, and copy them to your computer. Convert HEIC photos to JPEG or PNG as they are copied.

### Apps

See installed apps with their version and size, largest first, to see what fills the device. Install an app from an `.ipa` file, or remove one.

### Device health

See storage use, battery charge, battery health and charge cycles, and the device's model, serial number and iOS version. Battery health is saved each day you connect and shown as a chart over time. Export it all as a text file.

### Tools

Watch the device's live log, export crash reports and the pairing record, and restart or shut down the device. Keep an exported pairing record private: anyone who has it can read data from the unlocked device.

## Privacy

- Everything works offline. No accounts, no tracking, no adverts.
- When you select the version number, the app asks GitHub (api.github.com) for the latest release. It sends nothing else and nothing is downloaded. This is the only time the app goes online.
- **Report a Problem** opens a page on GitHub in your browser. Nothing is sent until you submit it there.
- The app keeps a log file, `iDeviceX.log`, in the `iDeviceX-data` folder. It records what the app does and any errors, including file names, to help fix problems. It never leaves your computer unless you send it. To find it, select **View Logs** in Settings.
- Your backups, settings and exports stay on your computer, in folders you choose.
- Battery health is saved in `battery-history.json` in the `iDeviceX-data` folder, so it can be shown over time. It stays on your computer.
- A backup password is saved only if you tick **Remember the password**, and then only in your system's password store (Keychain on macOS, Credential Manager on Windows, the Secret Service on Linux). Otherwise it is used only while the backup is open.
- The app talks only to your iPhone or iPad, over the USB cable or your own Wi-Fi network.

## Download

1. Open the [Releases page](https://github.com/TariqMK/iDeviceX/releases).
2. Download the file for your computer:
   - Windows: `iDeviceX-vX.Y.Z-windows-x64.exe`. Run it; there is nothing to install.
   - macOS: `iDeviceX-vX.Y.Z-macos-arm64.zip`. Open it, then move **iDeviceX** to a folder such as Applications.
   - Linux: `iDeviceX-vX.Y.Z-linux-x64.tar.gz`. Unpack it and run `iDeviceX.AppImage`.
3. The app keeps its settings and backups in an `iDeviceX-data` folder next to it. Put the app in a folder you can write to, such as Documents or Applications.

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

1. In iDeviceX, open each device, select **Tools**, then **Unpair device**. This removes the pairing from your computer. If you turned on **Wi-Fi sync**, turn it off on the device's **Backup** tab first; it is a setting on the device.
2. Delete the app.
3. Delete the `iDeviceX-data` folder next to the app. It holds your settings, the log file, the battery history and, unless you chose another folder, your backups.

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

Before it starts, iDeviceX checks the free space on the drive that holds the backups. If it looks too small, it warns you and you choose whether to go on. A first backup can need up to the data in use on the device; later backups copy only what changed.

When the backup ends, iDeviceX verifies it: every file is there, the right size, and readable. This happens automatically when the backup is not encrypted, or when its password is saved. The result is shown with the backup message.

To protect your backups with a password, select **Turn on** next to **Encryption**. Tick **Remember the password** to save it in your system's password store, so you don't have to type it to open or restore a backup. Select **Forget it** to remove it.

To change the password, select **Change password**. Backups already made keep the password they were made with.

To back up without the cable, select **Turn on** under **Wi-Fi sync** while the device is connected by cable. Later, when the device and this computer are on the same Wi-Fi network, the device appears with a Wi-Fi mark and can be backed up.

> [!NOTE]
> On Linux, the usual `usbmuxd` service finds devices by cable only. Wi-Fi needs a version with network support, such as usbmuxd2.

> [!WARNING]
> Keep the backup password somewhere safe. Without it, an encrypted backup cannot be restored.

#### A backup asks for a password you did not set

The backup password belongs to the device, not to iDeviceX. It may have been set long ago in iTunes or Finder, or by a work or school profile. The device then encrypts every backup with it, whichever app makes the backup. The **Backup** tab shows a note when this is the case and no password is saved.

If you do not know the password, remove it on the device:

1. Open **Settings > General > Transfer or Reset iPhone > Reset > Reset All Settings**.
2. In iDeviceX, back up the device again.

> [!NOTE]
> **Reset All Settings** keeps your data, photos and apps. It resets settings such as Wi-Fi passwords, the wallpaper and the Home Screen layout. Backups made with the old password can still only be opened with that password.

### Restore a backup

1. Select **Backups** in the sidebar, or the **Backup** tab of a device.
2. Find the version you want, then select **Restore**.
3. Choose the device to restore to and confirm. If you saved the password, leave the password field empty.

> [!IMPORTANT]
> Turn off **Find My** on the device before you restore. The device refuses the restore while it is on.

### Restore only some data

Put back only Contacts, Calendars, Notes, Messages, Call history, Safari, Voice Memos or Voicemail from a backup. Everything else on the device stays as it is now.

> [!WARNING]
> The chosen data on the device is replaced, not merged. For example, contacts added since the backup was made are lost from the device.

> [!NOTE]
> If the chosen data syncs with iCloud on the device (for example iCloud Contacts or Messages in iCloud), iCloud may replace the restored data with its own copy. Turn that sync off in the device's Settings before you restore.

1. Turn off **Find My** on the device.
2. Open the backup that holds the data you want back. See [Open a backup](#open-a-backup).
3. Select **Restore selected data…**.
4. Tick the kinds of data to put back. Only the kinds that this backup holds are listed.
5. Choose the device. If its backups are encrypted and the password is not saved, enter its backup password.
6. Select **Restore to device…**, read the message, then select **Back up and restore**.

iDeviceX then does three steps:

1. It backs up the device. This backup is kept as a normal version, so you can go back to it.
2. In a working copy of that backup, it replaces the chosen data with the copy from the old backup.
3. It restores the working copy to the device. The device restarts at the end.

### Open a backup

1. Select **Backups** in the sidebar.
2. Find the backup, then select **Open**.
3. If the backup is encrypted, enter its password and select **Unlock**. This takes a few seconds.
4. Double-click folders to look inside. App folders are under **Apps**.
5. Select the files or folders you want, then select **Copy to computer** and choose a folder.

Backups from iOS 5 and later can be opened.

### Check a backup

- To check that a backup is complete, select **Verify** (the shield) on its row. iDeviceX checks that every file is there, the right size, and, for an encrypted backup, readable with its password. View Logs lists any file with a problem.
- To check that iDeviceX can read the data inside, open the backup and select **Check data**. It shows each kind of data with what was read, "Not in this backup", or the error. If something cannot be read, select **Report a Problem**.

Both checks only read the backup. They never change it.

### Save messages, notes and other data

> [!NOTE]
> iOS does not let a computer read messages, notes or other app data from a connected device. They come from a backup. Back up the device first.

Open a backup. A tab appears for each kind of data the backup holds: **Messages**, **WhatsApp**, **WhatsApp Business**, **Contacts**, **Calendars**, **Notes**, **Calls**, **Voicemail**, **Voice Memos** and **Safari**.

To save messages or WhatsApp chats:

1. Select a conversation to read it.
2. Select **Export conversation** or **Export all**.
3. Tick **Web page (HTML)**, **PDF**, **Spreadsheet (CSV)** and **Include attachments** as you like.
4. Select **Choose folder…**.

To save notes:

1. Select a note to read it. Use the folder menu and **Search** to find notes.
2. Select **Export note**, or **Export all** (**Export these** when a folder or search is chosen).
3. Tick **Text**, **Web page (HTML)** and **PDF** as you like, then select **Choose folder…**.

To save other data:

- **Contacts**: select **Export vCard** or **Export CSV**.
- **Calendars**: choose a calendar or **All calendars**, then select **Export iCal** or **Export CSV**. Repeating events keep their repeat rule in iCal.
- **Calls**: select **Export CSV**.
- **Voicemail** and **Voice Memos**: select **Export all**, or select recordings and then **Export selected**. Ctrl-click (Cmd-click on macOS) selects more than one.
- **Safari**: choose **History**, **Bookmarks** or **Reading List**, then select **Export CSV**. **Export HTML** saves bookmarks as a file that any browser can import.
- **Reminders**: choose a list, and **All, with completed** to include completed reminders. Select **Export iCal** (to-dos for calendar apps) or **Export CSV**.
- **Health** (encrypted backups only): select a kind of data to see it per day. Select **Export** for that kind or **Export all** as CSV.

Exports that make several files go into a new folder, such as "Messages - <device>" or "Notes - <device>". Nothing is overwritten.

WhatsApp chats include photos, videos, voice messages, documents and stickers when the backup holds them. Shared contacts and locations are shown as text. Group events and Status updates are left out.

> [!NOTE]
> - A PDF of a chat shows up to 200 photos in JPEG, PNG, GIF or WebP format. Other attachments, such as HEIC photos, are listed by name. Tick **Include attachments** to save every file beside the PDF.
> - Notes locked with a note password cannot be read.
> - Voicemail is usually saved as AMR audio. Play it with VLC or another player that supports AMR.
> - Call history and Health data are in encrypted backups only.
> - Health data is named for weight, heart rate, steps, distance, resting and active energy, and flights climbed. Other kinds are shown as "Health data type" with a number and their unit. Values are in the unit the device recorded.

### Export everything from a backup

1. Open a backup, then select **Export everything…**.
2. Untick any kind of data you do not want.
3. To limit the export to some dates, set **From** and **To**. Leave them empty for all dates.
4. Tick **Attachments and audio** and **PDF copies of chats and notes** as you like.
5. Select **Choose folder…**.

Everything goes into one new folder named "<device> data <date>". Contacts and bookmarks have no dates, so they are always exported in full.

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

### Get photos back from a backup

To recover a photo deleted from the device, use a backup or version made before it was deleted.

1. Select **Backups** in the sidebar.
2. Find the backup or version, then select **Open**.
3. Select **Photos**. It works like the device's **Photos** tab: choose photos, choose a HEIC option, then select **Export**.

> [!NOTE]
> With iCloud Photos on, photos are kept in iCloud, not in the backup. The **Photos** tab then shows few or no photos.

### Compare two backups

1. Select **Backups** in the sidebar.
2. On a backup's row, select **Compare** (two arrows). It appears when the device has more than one backup.
3. Choose the **Older** and **Newer** backup, then select **Compare**.

iDeviceX lists, for each kind of data, what was added, removed or changed: photos and videos, apps, messages and WhatsApp chats, contacts, notes, calendar events, calls, voicemail, voice memos and Safari bookmarks. Encrypted backups need their password, unless it is saved. The backups are not changed.

### Tidy up old versions

Keep-rules are off until you turn them on.

1. Select **Settings** in the sidebar.
2. Under **Older versions**, tick **Use keep-rules** and set the rules: keep every version for some days, then one a week, then one a month, then one a year.
3. Select **Backups** in the sidebar, then **Tidy up versions…**. The device's **Backup** tab has the same button.
4. Read the list of versions the rules don't keep, then select **Move to Trash** (**Move to Recycle Bin** on Windows).

The latest backup of each device is always kept. Files a removed version shares with versions you keep stay in those versions.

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
    npm run test:ui

`npm run test:ui` builds the interface and opens it in Playwright's Chromium, with the made-up data in `assets/screenshot-mock.js` in place of the Rust side. The first time, install the browser with `npx playwright install chromium`. The release workflow runs these tests too.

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

GitHub's macOS (Apple silicon) runners are sometimes full. A build job then waits 15 minutes, runs no steps and is cancelled with "The job was not acquired by Runner". `.github/workflows/retry-release.yml` then re-runs the failed jobs, at most twice, and the release finishes with the same version. It never re-runs a job that failed for another reason, such as a test or build error. If both retries fail, open the run on GitHub and select **Re-run failed jobs**.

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
- `backupphotos.rs`: the **Photos** tab of an open backup: the camera roll, albums, previews and export.
- `compare.rs`: **Compare**: two backups of a device, compared by their data.
- `reminders.rs`, `health.rs`: Reminders and Health data from backups.
- `history.rs`: battery health over time, in `battery-history.json`.
- `verify.rs`: **Verify**: every file of a backup is there, the right size and readable.
- `datacheck.rs`: **Check data**: reads each kind of data in an open backup and reports how it went.
- `partial.rs`: restoring only some data: a fresh backup, a working copy with the chosen data replaced, then a restore.
- `backupread.rs`: opening and unlocking backups, and copying files out of them.
- `backupdata.rs`: messages and contacts from backups, and their exports.
- `whatsapp.rs`: WhatsApp and WhatsApp Business chats from backups, shown and exported like messages.
- `records.rs`: calendars, call history, voicemail, voice memos and Safari from backups.
- `notes.rs`: notes from backups.
- `exportall.rs`: **Export everything**.
- `pdf.rs`: PDF export with bundled Noto fonts (`src-tauri/fonts`), font fallback to the computer's own fonts, and right-to-left text.
- `apps.rs`, `tools.rs`: apps, console and crash reports.
- `appdata.rs`: the portable data folder and settings.
- `applog.rs`: the log file, `iDeviceX.log`, which trims itself and shows the home folder as `~`.
- `update.rs`: the update check and the Report a Problem link.
- `ops.rs`: progress and Cancel for long tasks.

Safety rules in the code:

- Each backup version is a set of hard links. Before a file is written, its link is removed, so other versions never change.
- Old versions are removed only after you confirm the list in **Tidy up versions…**, and they go to the Trash. The latest backup of each device is never offered.
- Restore works on a linked copy of the backup, never on the original.
- Partial restore changes only its working copy. Every changed file, the file list included, is written as a new file and renamed into place, so linked versions never change.
- An encrypted backup is decrypted in memory only. Nothing decrypted is written to disk except files you copy out.
- Before a file on the device is deleted, a copy is saved so **Undo** can put it back.
- Files deleted on the computer go to the Trash or Recycle Bin.
- The Photos library folders on the device (`DCIM`, `PhotoData`) are read-only.

</details>

<details>
<summary><strong>When Apple releases a new iPhone, iPad, iOS or iPadOS</strong></summary>

For a new iPhone or iPad:

1. Add its model codes (for example `iPhone19,2`) to `model_name()` in `src-tauri/src/device.rs`, with a test line. Most iPads have one code for Wi-Fi and one for cellular. Some iPhones have one code for the US and one for other countries.
2. Apple publishes only model numbers (for example A3472), not model codes. Take the codes from [EveryMac](https://everymac.com/devices/by-identifier/all-iphone-model-identifiers.html), [AppleDB](https://appledb.dev) or Xcode's device list. Add a code only when two sources agree.

> [!NOTE]
> A device that is not in the list still works. The app shows its model code in place of its name.

For a new iOS or iPadOS:

1. Check for a new release of the `idevice` crate that supports it. The crate is pinned and patched in `src-tauri/vendor/idevice`. Read `PATCHED.md` there before you upgrade.
2. Back up a real device on the new iOS. Open the backup and check every tab.
3. If a tab shows nothing or fails, check the database it reads for renamed tables or moved files:

   | Tab | Code | File in the backup |
   |---|---|---|
   | Messages, Contacts | `backupdata.rs` | `Library/SMS/sms.db`, `Library/AddressBook/AddressBook.sqlitedb` |
   | Notes | `notes.rs` | `NoteStore.sqlite` (Notes app group) |
   | Reminders | `reminders.rs` | `Container_v1/Stores/Data-*.sqlite` (Reminders app group) |
   | Photos | `backupphotos.rs` | `Media/DCIM`, `Media/PhotoData/Photos.sqlite` |
   | Health | `health.rs` | `Health/healthdb_secure.sqlite` |
   | Calendars, Calls, Voicemail, Safari | `records.rs` | `Calendar.sqlitedb`, `CallHistory.storedata`, `voicemail.db`, Safari `History.db` and `Bookmarks.db` |
   | WhatsApp | `whatsapp.rs` | `ChatStorage.sqlite` (changes with WhatsApp updates, not iOS) |

4. Run `cargo test`. The tests use made-up databases, so a pass does not prove the new iOS works. The real backup is the test.

</details>

## Disclaimer

iDeviceX works, and you can verify its backups. But no single tool should be the only thing standing between you and losing your photos, messages and other data. Cables come loose, disks fail, and software has bugs, this app included.

- Back up the same device another way as well: iCloud Backup, Finder on a Mac, or the Apple Devices app or iTunes on Windows.
- Keep backups on more than one disk, and at least one copy somewhere other than your computer.
- Now and then, open or verify a backup to make sure you can get your data back.

iDeviceX is provided as is, without any warranty, as set out in the [licence](LICENSE). You use it at your own risk.

## Licence

iDeviceX is free software under the [GNU General Public License v3.0 or later](LICENSE).

iDeviceX is not affiliated with or endorsed by Apple Inc. iPhone and iPad are trademarks of Apple Inc.
