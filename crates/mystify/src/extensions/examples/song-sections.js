// @name Song Sections
// @description Bookmark A-B sections of songs, loop a section, or play only your saved sections across a playlist.
// @about Select one or more start-to-end sections of any song so you can loop your favorite part, skip sections you dislike, or play an entire playlist hearing only your bookmarked highlights.
// @about Shift+I marks section start, Shift+O saves section end, Shift+L loops the first saved section, and Shift+P toggles Sections-only playback mode. Click "Song sections" in the player menu to jump, loop, or clear sections.
// @icon Layers
// @category Playback, Shortcuts
// @example Save a section: Press Shift+I at the start of a chorus or solo, then press Shift+O at the end.
// @example Loop or highlights-only: Press Shift+L to loop a section, or press Shift+P to play only saved sections and automatically skip everything else in a playlist.
// @version 1.0
// @author Mystify

(function SongSections() {
    const { Player, LocalStorage, Playbar, Keyboard, PopupModal, showNotification } = Spicetify;
    const key = () => Player.data?.item?.uri;
    const sectionKey = (uri) => `sections:${uri}`;
    const ONLY_MODE_KEY = "sections_only_mode";

    let markStartMs = null;
    let loopingIndex = -1;
    let sectionsOnly = LocalStorage.get(ONLY_MODE_KEY) === "1";
    let lastUri = null;
    let lastSeekAt = 0;

    const sectionsBtn = new Playbar.Button("Song sections", "Layers", openSectionsModal);
    const onlyBtn = new Playbar.Button("Sections-only mode", "Forward", toggleSectionsOnly);

    Keyboard.registerShortcut("shift+i", markStart);
    Keyboard.registerShortcut("shift+o", saveSectionEnd);
    Keyboard.registerShortcut("shift+l", toggleLoop);
    Keyboard.registerShortcut("shift+p", toggleSectionsOnly);

    Player.addEventListener("songchange", onTrackChange);
    Player.addEventListener("onprogress", onProgress);
    refresh();

    function loadSections(uri) {
        if (!uri) return [];
        try {
            const raw = LocalStorage.get(sectionKey(uri));
            const parsed = raw ? JSON.parse(raw) : [];
            if (!Array.isArray(parsed)) return [];
            return parsed
                .filter((s) => s && typeof s.start === "number" && typeof s.end === "number" && s.end > s.start)
                .sort((a, b) => a.start - b.start);
        } catch {
            return [];
        }
    }

    function saveSections(uri, list) {
        if (!uri) return;
        const sorted = [...list].sort((a, b) => a.start - b.start);
        LocalStorage.set(sectionKey(uri), JSON.stringify(sorted));
    }

    function seekSafe(ms) {
        const now = Date.now();
        if (now - lastSeekAt < 250) return;
        lastSeekAt = now;
        Player.seek(Math.max(2, Math.round(ms)));
    }

    function onTrackChange() {
        const uri = key();
        if (uri !== lastUri) {
            lastUri = uri;
            markStartMs = null;
            loopingIndex = -1;
            if (sectionsOnly && uri) {
                const list = loadSections(uri);
                if (list.length > 0 && Player.getProgress() + 250 < list[0].start) {
                    seekSafe(list[0].start);
                }
            }
        }
        refresh();
    }

    function refresh() {
        const uri = key();
        const sections = loadSections(uri);
        if (loopingIndex >= 0 && sections[loopingIndex]) {
            const sec = sections[loopingIndex];
            sectionsBtn.label = `Looping ${sec.name} (${Player.formatTime(sec.start)}-${Player.formatTime(sec.end)})`;
        } else if (sections.length > 0) {
            sectionsBtn.label = `Song sections (${sections.length})`;
        } else {
            sectionsBtn.label = "Song sections";
        }
        onlyBtn.label = sectionsOnly ? "Sections-only: On" : "Sections-only: Off";
    }

    function markStart() {
        const uri = key();
        if (!uri) return;
        markStartMs = Math.max(0, Math.round(Player.getProgress()));
        showNotification(`Section start marked at ${Player.formatTime(markStartMs)} (press Shift+O at end)`);
    }

    function saveSectionEnd() {
        const uri = key();
        if (!uri) return;
        const now = Math.max(1, Math.round(Player.getProgress()));
        if (markStartMs === null) {
            markStartMs = now;
            showNotification(`Section start marked at ${Player.formatTime(now)} (press Shift+O again at end)`);
            return;
        }
        const start = Math.min(markStartMs, now);
        const end = Math.max(markStartMs, now);
        if (end - start < 500) {
            showNotification("Section must be at least half a second long", true);
            return;
        }
        const list = loadSections(uri);
        const name = `Section ${list.length + 1}`;
        list.push({ name, start, end });
        saveSections(uri, list);
        markStartMs = null;
        showNotification(`Saved ${name} (${Player.formatTime(start)}-${Player.formatTime(end)})`);
        refresh();
    }

    function toggleLoop() {
        const uri = key();
        const list = loadSections(uri);
        if (list.length === 0) {
            showNotification("No saved sections for this track yet (Shift+I then Shift+O)", true);
            return;
        }
        if (loopingIndex >= 0) {
            loopingIndex = -1;
            showNotification("Section loop off");
        } else {
            loopingIndex = 0;
            const sec = list[0];
            seekSafe(sec.start);
            showNotification(`Looping ${sec.name} (${Player.formatTime(sec.start)}-${Player.formatTime(sec.end)})`);
        }
        refresh();
    }

    function toggleSectionsOnly() {
        sectionsOnly = !sectionsOnly;
        LocalStorage.set(ONLY_MODE_KEY, sectionsOnly ? "1" : "0");
        showNotification(sectionsOnly ? "Sections-only playback enabled" : "Sections-only playback disabled");
        if (sectionsOnly) {
            enforceSectionsOnly(Player.getProgress());
        }
        refresh();
    }

    function enforceSectionsOnly(ms) {
        if (!sectionsOnly || loopingIndex >= 0 || typeof ms !== "number") return;
        const uri = key();
        const list = loadSections(uri);
        if (list.length === 0) return;

        // If inside a saved section, let it keep playing.
        for (const sec of list) {
            if (ms >= sec.start - 250 && ms < sec.end) return;
        }
        // Otherwise jump to the next saved section after the current playhead.
        const nextSec = list.find((sec) => sec.start > ms);
        if (nextSec) {
            seekSafe(nextSec.start);
            return;
        }
        // Past the final saved section: advance to the next track in the playlist/queue.
        const now = Date.now();
        if (now - lastSeekAt >= 500) {
            lastSeekAt = now;
            Player.next();
        }
    }

    function onProgress(ms) {
        const uri = key();
        if (!uri || typeof ms !== "number") return;
        const list = loadSections(uri);
        if (loopingIndex >= 0) {
            const sec = list[loopingIndex];
            if (!sec) {
                loopingIndex = -1;
                refresh();
                return;
            }
            if (ms >= sec.end) {
                seekSafe(sec.start);
            }
            return;
        }
        if (sectionsOnly) {
            enforceSectionsOnly(ms);
        }
    }

    function openSectionsModal() {
        const uri = key();
        if (!uri) {
            showNotification("Play a track to manage song sections", true);
            return;
        }
        const list = loadSections(uri);
        const title = Player.data?.item?.name || "Current track";
        const items = list.length
            ? list.map((s, i) => `${i + 1}. ${s.name}: ${Player.formatTime(s.start)} - ${Player.formatTime(s.end)}${loopingIndex === i ? "  [Looping]" : ""}`)
            : ["No sections saved yet. Press Shift+I at the start and Shift+O at the end."];

        const buttons = [];
        list.slice(0, 3).forEach((s, i) => {
            buttons.push({
                id: `play_${i}`,
                label: `Jump: ${s.name}`,
                primary: i === 0,
                onClick: () => seekSafe(s.start),
            });
            buttons.push({
                id: `loop_${i}`,
                label: loopingIndex === i ? `Stop loop: ${s.name}` : `Loop: ${s.name}`,
                onClick: () => {
                    if (loopingIndex === i) {
                        loopingIndex = -1;
                        showNotification("Section loop off");
                    } else {
                        loopingIndex = i;
                        seekSafe(s.start);
                        showNotification(`Looping ${s.name}`);
                    }
                    refresh();
                },
            });
        });
        buttons.push({
            id: "mark",
            label: markStartMs === null ? "Mark start here" : `Save end (from ${Player.formatTime(markStartMs)})`,
            onClick: () => {
                if (markStartMs === null) markStart();
                else saveSectionEnd();
            },
        });
        buttons.push({
            id: "only_mode",
            label: sectionsOnly ? "Sections-only: On" : "Sections-only: Off",
            onClick: toggleSectionsOnly,
        });
        if (list.length > 0) {
            buttons.push({
                id: "clear_all",
                label: "Clear sections",
                danger: true,
                onClick: () => {
                    loopingIndex = -1;
                    saveSections(uri, []);
                    showNotification("Cleared saved sections for this track");
                    refresh();
                },
            });
        }

        PopupModal.display({
            title: `Song sections - ${title}`,
            text: "Shift+I marks start, Shift+O saves end, Shift+L loops, Shift+P toggles Sections-only mode across playlists.",
            sections: [{ heading: "Saved sections", items }],
            buttons,
        });
    }
})();
