// A stand-in for the Rust side of iDeviceX, used only by make_screenshots.mjs to show the real interface
// with made-up sample data in a browser. No real people, devices, paths or accounts appear here.
(function () {
  const VERSION = window.__SCREENSHOT_VERSION__ || "1.0.0";
  const T0 = Date.UTC(2026, 10, 28, 9, 15);
  const MIN = 60000;
  const DAY = 86400000;

  const device = { udid: "00008120-001A2B3C4D5E6F70", name: "Alex's iPhone", model: "iPhone 15 Pro", ios_version: "26.1", connection: "USB", paired: true };
  const ipad = { udid: "00008103-000B1C2D3E4F5A60", name: "Kitchen iPad", model: "iPad Air (5th generation)", ios_version: "26.1", connection: "Wi-Fi", paired: true };

  const overview = {
    udid: device.udid,
    name: device.name,
    model: device.model,
    product_type: "iPhone16,1",
    ios_version: "26.1",
    build: "23B85",
    serial: "F4KXQ7Y2N1",
    model_number: "MTUX3B/A",
    phone_number: "+44 7700 900456",
    imei: "35 000000 000000 0",
    wifi_address: "00:00:5e:00:53:2a",
    bluetooth_address: "00:00:5e:00:53:2b",
    storage_total: 256e9,
    storage_free: 91.4e9,
    battery: { level: 76, charging: false, health_percent: 91, cycle_count: 287, design_capacity: 3274, full_capacity: 2979 },
    backup_encrypted: true,
    missing: [],
  };

  const backupRoot = "/Users/alex/iDeviceX-data/Backups";
  const B = (over) => Object.assign({ udid: device.udid, device_name: device.name, model: device.model, ios_version: "26.1", encrypted: true, complete: true }, over);
  const backups = [
    B({ path: `${backupRoot}/${device.udid}`, kind: "current", date: T0 }),
    B({ path: `${backupRoot}/${device.udid}-2026-11-21`, kind: "version", date: T0 - 7 * DAY, ios_version: "26.1" }),
    B({ path: `${backupRoot}/${device.udid}-2026-11-07`, kind: "version", date: T0 - 21 * DAY, ios_version: "26.0.1" }),
    B({ path: `${backupRoot}/${ipad.udid}`, kind: "current", udid: ipad.udid, device_name: ipad.name, model: ipad.model, date: T0 - 3 * DAY, encrypted: false }),
  ];
  const sizes = [54.2e9, 53.8e9, 52.9e9, 18.6e9];

  const convs = [
    { id: 1, title: "Priya Shah", handles: ["+447700900123"], service: "iMessage", count: 48, last_date: T0 - 40 * MIN, last_text: "Perfect, see you at 7 then" },
    { id: 2, title: "Climbing club", handles: ["+447700900321", "tom@example.org", "+447700900654"], service: "iMessage", count: 212, last_date: T0 - 3 * 60 * MIN, last_text: "Who's in for Thursday?" },
    { id: 3, title: "Mum", handles: ["+447700900777"], service: "iMessage", count: 530, last_date: T0 - DAY, last_text: "Call me when you land" },
    { id: 4, title: "Northside Dental", handles: ["+441134960000"], service: "SMS", count: 6, last_date: T0 - 2 * DAY, last_text: "Reminder: check-up on Mon 1 Dec at 10:30" },
    { id: 5, title: "Jordan Lee", handles: ["jordan@example.com"], service: "iMessage", count: 91, last_date: T0 - 5 * DAY, last_text: "Sent you the photos from the trip" },
    { id: 6, title: "Sam Okafor", handles: ["+447700900888"], service: "iMessage", count: 17, last_date: T0 - 9 * DAY, last_text: "Thanks again for the lift!" },
  ];
  const M = (id, mins, from_me, text, attachments = []) => ({ id, date: T0 - 40 * MIN - mins * MIN, from_me, sender: from_me ? "Me" : "Priya Shah", text, service: "iMessage", attachments });
  const msgs = {
    1: [
      M(1, 95, false, "Are we still on for Friday?"),
      M(2, 93, true, "Yes! Table's booked for 7 at the Italian place on Park Row"),
      M(3, 90, false, "Lovely. I'll bring the photos from the walk", []),
      M(4, 62, false, "", [{ name: "IMG_4021.HEIC", mime: "image/heic", size: 2_412_000, path: "x" }]),
      M(5, 60, true, "That view from the top is great"),
      M(6, 2, true, "Running 10 minutes late, sorry"),
      M(7, 0, false, "Perfect, see you at 7 then"),
    ],
  };

  const P = (o) => Object.assign({ id: 0, name: "", first: "", middle: "", last: "", nickname: "", organization: "", job_title: "", note: "", birthday: "", phones: [], emails: [], addresses: [], urls: [] }, o);
  const people = [
    P({ id: 1, name: "Priya Shah", first: "Priya", last: "Shah", phones: [{ label: "Mobile", value: "+44 7700 900123" }], emails: [{ label: "Home", value: "priya@example.com" }] }),
    P({ id: 2, name: "Jordan Lee", first: "Jordan", last: "Lee", emails: [{ label: "Work", value: "jordan@example.com" }] }),
    P({ id: 3, name: "Northside Dental", organization: "Northside Dental", phones: [{ label: "Work", value: "0113 496 0000" }] }),
  ];

  // Simple painted "photos": sky, hills and a sun, in a few calm palettes.
  const palettes = [
    ["#9cc3d5", "#5d8a66", "#3f6b4a", "#f4e3b1"],
    ["#f2c6a0", "#c98b6b", "#8a5a4a", "#fff1d6"],
    ["#b8c7e0", "#7d8fb3", "#4e5d80", "#e8eef7"],
    ["#d9e4c8", "#9fb880", "#6d8a52", "#fffbe6"],
    ["#f0d7c0", "#d49a76", "#6f7f8c", "#fde9c9"],
    ["#c4dde3", "#86b0a3", "#476c66", "#fdf6e3"],
  ];
  function paint(i) {
    const c = document.createElement("canvas");
    c.width = c.height = 240;
    const g = c.getContext("2d");
    const [sky, hill, near, sun] = palettes[i % palettes.length];
    g.fillStyle = sky;
    g.fillRect(0, 0, 240, 240);
    g.fillStyle = sun;
    g.beginPath();
    g.arc(60 + ((i * 37) % 120), 70 + ((i * 13) % 30), 22, 0, Math.PI * 2);
    g.fill();
    g.fillStyle = hill;
    g.beginPath();
    g.moveTo(0, 150 + (i % 3) * 10);
    g.quadraticCurveTo(90, 90 + (i % 4) * 12, 240, 140);
    g.lineTo(240, 240);
    g.lineTo(0, 240);
    g.fill();
    g.fillStyle = near;
    g.beginPath();
    g.moveTo(0, 200);
    g.quadraticCurveTo(140, 150 + (i % 5) * 8, 240, 190);
    g.lineTo(240, 240);
    g.lineTo(0, 240);
    g.fill();
    return c.toDataURL("image/jpeg", 0.85);
  }
  const photos = [];
  for (let i = 0; i < 30; i++) {
    const n = 4200 - i * 7;
    const ext = i % 4 === 3 ? "JPG" : i % 7 === 5 ? "MOV" : "HEIC";
    photos.push({ path: `/DCIM/104APPLE/IMG_${n}.${ext}`, name: `IMG_${n}.${ext}`, size: ext === "MOV" ? 38_400_000 : 2_100_000 + i * 31_000, modified: T0 - i * 2.3 * DAY, video: ext === "MOV" });
  }

  const handlers = {
    app_info: () => ({
      version: VERSION,
      os: "macos",
      os_version: "macOS 26.1",
      log_path: "/Users/alex/iDeviceX-data/iDeviceX.log",
      data_dir: "/Users/alex/iDeviceX-data",
      data_error: null,
      settings_warning: null,
      backup_folder: "",
      backup_root: backupRoot,
    }),
    list_devices: () => [device, ipad],
    device_overview: () => overview,
    list_backups: () => ({ backups, notes: [] }),
    backup_size: (a) => sizes[backups.findIndex((b) => b.path === a.path)] ?? 1e9,
    backup_open: () => ({ id: "s1", device_name: device.name, encrypted: true, files: 182_406 }),
    backup_contents: () => ({
      messages: true,
      whatsapp: true,
      whatsapp_business: false,
      contacts: true,
      calendars: true,
      notes: true,
      calls: true,
      voicemail: true,
      memos: true,
      safari: true,
    }),
    backup_calendars: () => ({
      calendars: [
        { id: 1, title: "Home", color: "#0F766E", count: 3 },
        { id: 2, title: "Work", color: "#B45309", count: 2 },
      ],
      events: [
        { id: 1, calendar_id: 1, calendar: "Home", title: "Dinner with Priya", location: "Park Row, Leeds", notes: "Table for two at 7", url: "", start: T0 + 2 * DAY + 600 * MIN, end: T0 + 2 * DAY + 720 * MIN, all_day: false, repeats: "" },
        { id: 2, calendar_id: 2, calendar: "Work", title: "Team planning", location: "Room 3", notes: "", url: "", start: T0 + DAY, end: T0 + DAY + 60 * MIN, all_day: false, repeats: "Every week" },
        { id: 3, calendar_id: 1, calendar: "Home", title: "Climbing", location: "The Depot", notes: "Bring shoes and chalk", url: "", start: T0 - 2 * DAY, end: T0 - 2 * DAY + 90 * MIN, all_day: false, repeats: "Every 2 weeks" },
        { id: 4, calendar_id: 1, calendar: "Home", title: "Mum's birthday", location: "", notes: "", url: "", start: Date.UTC(2026, 10, 20), end: Date.UTC(2026, 10, 21) - 1000, all_day: true, repeats: "Every year" },
        { id: 5, calendar_id: 2, calendar: "Work", title: "Dentist check-up", location: "Northside Dental", notes: "", url: "", start: T0 - 9 * DAY, end: T0 - 9 * DAY + 30 * MIN, all_day: false, repeats: "" },
      ],
    }),
    backup_restorable: () => ["contacts", "calendars", "notes", "messages", "calls", "safari", "memos", "voicemail"],
    backup_calls: () => [
      { id: 1, date: T0 - 50 * MIN, duration: 0, number: "+447700900123", name: "Priya Shah", direction: "Missed", kind: "Phone" },
      { id: 2, date: T0 - 3 * 60 * MIN, duration: 754, number: "+447700900777", name: "Mum", direction: "Outgoing", kind: "FaceTime Video" },
      { id: 3, date: T0 - DAY, duration: 125, number: "+441134960000", name: "Northside Dental", direction: "Incoming", kind: "Phone" },
      { id: 4, date: T0 - 2 * DAY, duration: 61, number: "+447700900888", name: "Sam Okafor", direction: "Incoming", kind: "WhatsApp" },
      { id: 5, date: T0 - 4 * DAY, duration: 1820, number: "jordan@example.com", name: "Jordan Lee", direction: "Outgoing", kind: "FaceTime Audio" },
    ],
    backup_recordings: (a) =>
      a.kind === "voicemail"
        ? [
            { id: 1, date: T0 - 50 * MIN, duration: 31, title: "Priya Shah", number: "+447700900123", deleted: false, domain: "HomeDomain", path: "x.amr", size: 48_200 },
            { id: 2, date: T0 - 6 * DAY, duration: 12, title: "+44 7700 900999", number: "+447700900999", deleted: true, domain: "HomeDomain", path: "", size: 0 },
          ]
        : [
            { id: 1, date: T0 - DAY, duration: 3725, title: "Band practice", number: "", deleted: false, domain: "d", path: "a.m4a", size: 31_400_000 },
            { id: 2, date: T0 - 5 * DAY, duration: 95, title: "Shopping list", number: "", deleted: false, domain: "d", path: "b.m4a", size: 790_000 },
            { id: 3, date: T0 - 20 * DAY, duration: 12, title: "New Recording 3", number: "", deleted: true, domain: "d", path: "c.m4a", size: 98_000 },
          ],
    backup_safari: () => ({
      history: [
        { id: 1, date: T0 - 20 * MIN, title: "Leeds weather forecast", url: "https://weather.example.com/leeds" },
        { id: 2, date: T0 - 2 * 60 * MIN, title: "Climbing walls near me", url: "https://climb.example.org/walls?near=leeds" },
        { id: 3, date: T0 - DAY, title: "Train times", url: "https://trains.example.com/" },
      ],
      bookmarks: [
        { id: 1, title: "News", url: "https://news.example.com/", folder: "Favourites" },
        { id: 2, title: "Recipes", url: "https://food.example.org/", folder: "Favourites / Cooking" },
      ],
      reading_list: [{ id: 3, title: "A long read about mountains", url: "https://read.example.net/mountains" }].map((b) => ({ ...b, folder: "" })),
    }),
    backup_notes: () => [
      { id: 1, title: "Shopping", folder: "Notes", created: T0 - 3 * DAY, modified: T0 - 30 * MIN, text: "Shopping\nEggs\nMilk\nBread\nTomatoes", locked: false, deleted: false },
      { id: 2, title: "Trip ideas", folder: "Travel", created: T0 - 30 * DAY, modified: T0 - 2 * DAY, text: "Trip ideas\nLake District in spring\nEdinburgh for the festival", locked: false, deleted: false },
      { id: 3, title: "Diary", folder: "Notes", created: T0 - 40 * DAY, modified: T0 - 5 * DAY, text: "", locked: true, deleted: false },
      { id: 4, title: "Old list", folder: "Notes", created: T0 - 60 * DAY, modified: T0 - 20 * DAY, text: "Old list\nThings to fix", locked: false, deleted: true },
    ],
    backup_list: () => [],
    backup_conversations: () => convs,
    backup_messages: (a) => msgs[a.chat] || [],
    backup_contacts: () => people,
    saved_password: () => true,
    password_store_name: () => "Keychain",
    device_backup_folder: () => ({ path: backupRoot, custom: false }),
    list_photos: () => photos,
    photo_thumbnails: (a) => a.paths.map((p) => [p, paint(photos.findIndex((x) => x.path === p))]),
    photo_albums: () => [{ name: "Lake District", paths: photos.slice(0, 9).map((p) => p.path) }, { name: "Birthdays", paths: photos.slice(12, 16).map((p) => p.path) }],
    heic_support: () => ({ available: true, note: "" }),
    undo_info: () => null,
  };

  let callback = 0;
  window.__TAURI_INTERNALS__ = {
    transformCallback: () => ++callback,
    unregisterCallback: () => {},
    invoke: async (cmd, args) => (cmd in handlers ? handlers[cmd](args || {}) : null),
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
})();
