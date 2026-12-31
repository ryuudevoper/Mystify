// @name Animated Covers
// @description Plays Apple Music animated album covers via Mystify's cover video hook.
// @about Fetches matching square animated album covers, resolves the H.264 MP4 stream for your chosen quality, caches direct Apple CDN links locally to reduce network requests, and applies them with Mystify.player.setCoverVideo().
// @icon Sparkles
// @category Appearance, Playback
// @example Toggle quickly: Use "Animated cover" in the player menu (...) or configure quality in Settings -> Extensions.
// @version 1.0.0
// @author omar-bakrr
// @permission network

(function AnimatedCovers() {
    const { Player, LocalStorage, Playbar, showNotification } = Spicetify;
    const { settings, player } = Mystify;

    const API_URL = "https://artwork.m8tec.top/api/v1/artwork/search";
    const CACHE_KEY = "animated-covers:cache:v1";
    const MAX_CACHE_ENTRIES = 200;
    const MISSING_TTL_MS = 24 * 60 * 60 * 1000;

    const PROFILES = {
        low: { size: 486, bitrate: 750000 },
        medium: { size: 486, bitrate: 1100000 },
        high: { size: 768, bitrate: 2100000 },
    };

    settings.define([
        { id: "enabled", type: "toggle", label: "Enable animated covers", default: true },
        {
            id: "quality",
            type: "select",
            label: "Video quality",
            options: [
                { value: "low", label: "Low (486p, ~750 kbps)" },
                { value: "medium", label: "Medium (486p, ~1.1 Mbps)" },
                { value: "high", label: "High (768p, ~2.1 Mbps)" },
            ],
            default: "medium",
        },
        { id: "clearCache", type: "button", label: "Clear cached video links" },
    ]);

    let requestGen = 0;
    let activeVideoUrl = null;

    const toggleBtn = new Playbar.Button(
        "Animated cover",
        "Sparkles",
        () => {
            const next = !settings.get("enabled");
            settings.set("enabled", next);
            toggleBtn.active = next;
            showNotification(next ? "Animated covers enabled" : "Animated covers disabled");
            refresh();
        },
        false,
        Boolean(settings.get("enabled"))
    );

    settings.onChange(() => {
        toggleBtn.active = Boolean(settings.get("enabled"));
        refresh();
    });

    settings.onAction((id) => {
        if (id === "clearCache") {
            LocalStorage.remove(CACHE_KEY);
            activeVideoUrl = null;
            showNotification("Animated cover link cache cleared");
            refresh();
        }
    });

    Player.addEventListener("songchange", refresh);
    refresh();
    function loadCache() {
        try {
            const raw = LocalStorage.get(CACHE_KEY);
            return raw ? JSON.parse(raw) : {};
        } catch {
            return {};
        }
    }

    function saveCache(cache) {
        try {
            const entries = Object.entries(cache);
            if (entries.length > MAX_CACHE_ENTRIES) {
                entries.sort((a, b) => (a[1]?.ts || 0) - (b[1]?.ts || 0));
                cache = Object.fromEntries(entries.slice(entries.length - MAX_CACHE_ENTRIES));
            }
            LocalStorage.set(CACHE_KEY, JSON.stringify(cache));
        } catch {}
    }

    function baseName(name) {
        if (!name) return "";
        let end = name.length;
        for (const m of [" (", " [", " - "]) {
            const idx = name.indexOf(m);
            if (idx !== -1 && idx < end) end = idx;
        }
        return name.slice(0, end).toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
    }

    function isAppleHttpsUrl(raw) {
        try {
            const u = new URL(raw);
            return u.protocol === "https:" && u.hostname.endsWith(".apple.com");
        } catch {
            return false;
        }
    }

    function resolveUrl(base, rel) {
        try {
            return new URL(rel, base).toString();
        } catch {
            return null;
        }
    }

    function pickVariant(masterText, profile) {
        const lines = masterText.split(/\r?\n/);
        let best = null;
        for (let i = 0; i < lines.length; i++) {
            const line = lines[i].trim();
            if (!line.startsWith("#EXT-X-STREAM-INF:") || !line.includes('CODECS="avc1')) continue;
            const nextLine = (lines[i + 1] || "").trim();
            const resMatch = line.match(/RESOLUTION=(\d+)x(\d+)/);
            if (!nextLine || !resMatch) continue;
            const width = Number(resMatch[1]);
            const bwMatch = line.match(/AVERAGE-BANDWIDTH=(\d+)/) || line.match(/BANDWIDTH=(\d+)/);
            const bitrate = bwMatch ? Number(bwMatch[1]) : 0;
            const sizeDiff = Math.abs(width - profile.size);
            const bwDiff = Math.abs(bitrate - profile.bitrate);
            if (!best || sizeDiff < best.sizeDiff || (sizeDiff === best.sizeDiff && bwDiff < best.bwDiff)) {
                best = { sizeDiff, bwDiff, url: nextLine };
            }
        }
        return best ? best.url : null;
    }

    function pickSingleMp4(mediaText) {
        if (mediaText.includes("#EXT-X-KEY")) return null;
        const lines = mediaText.split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
        const mapLine = lines.find((l) => l.startsWith('#EXT-X-MAP:URI="'));
        if (!mapLine) return null;
        const start = '#EXT-X-MAP:URI="'.length;
        const end = mapLine.indexOf('"', start);
        if (end === -1) return null;
        const file = mapLine.slice(start, end);
        const segs = lines.filter((l) => !l.startsWith("#"));
        return segs.length > 0 && segs.every((l) => l === file) ? file : null;
    }

    function applyVideo(url) {
    if (url) {
        activeVideoUrl = url;
        player.setCoverVideo(url);
    } else if (activeVideoUrl) {
        activeVideoUrl = null;
        player.clearCoverOverride();
    }
}

    async function refresh() {
        const gen = ++requestGen;
        if (!settings.get("enabled")) return applyVideo(null);

        const item = Player.data?.item;
        const albumName = item?.album?.name || item?.album_name || "";
        const artistName = item?.artists?.[0]?.name || item?.artist?.name || item?.artist_name || "";
        const albumKey = item?.album?.uri || `${artistName}::${albumName}`;
        if (!albumName || !artistName) return applyVideo(null);



        const qualityKey = settings.get("quality") || "medium";
        const profile = PROFILES[qualityKey] || PROFILES.medium;
        const cache = loadCache();
        const cached = cache[albumKey];

        if (cached) {
            if (cached.missing && Date.now() - cached.ts < MISSING_TTL_MS) return applyVideo(null);
            const directUrl = cached.urls?.[qualityKey];
            if (directUrl && isAppleHttpsUrl(directUrl)) {
                cached.ts = Date.now();
                saveCache(cache);
                return applyVideo(directUrl);
            }
        }

        try {
            const searchRes = await fetch(`${API_URL}?artist=${encodeURIComponent(artistName)}&album=${encodeURIComponent(albumName)}`);
            if (gen !== requestGen) return;
            if (searchRes.status === 404) {
                cache[albumKey] = { missing: true, ts: Date.now() };
                saveCache(cache);
                return applyVideo(null);
            }
            if (!searchRes.ok) return applyVideo(null);

            const data = await searchRes.json();
            if (gen !== requestGen) return;
            const sameAlbum = typeof data?.album === "string" && baseName(data.album) === baseName(albumName);
            const masterUrl = sameAlbum && typeof data?.url === "string" ? data.url : null;
            if (!masterUrl || !isAppleHttpsUrl(masterUrl)) {
                cache[albumKey] = { missing: true, ts: Date.now() };
                saveCache(cache);
                return applyVideo(null);
            }

            const masterRes = await fetch(masterUrl);
            if (gen !== requestGen || !masterRes.ok) return;
            const variantRel = pickVariant(await masterRes.text(), profile);
            const mediaUrl = variantRel ? resolveUrl(masterUrl, variantRel) : null;
            if (!mediaUrl || !isAppleHttpsUrl(mediaUrl)) return applyVideo(null);

            const mediaRes = await fetch(mediaUrl);
            if (gen !== requestGen || !mediaRes.ok) return;
            const fileRel = pickSingleMp4(await mediaRes.text());
            const fileUrl = fileRel ? resolveUrl(mediaUrl, fileRel) : null;
            if (!fileUrl || !isAppleHttpsUrl(fileUrl)) return applyVideo(null);

            const existing = cache[albumKey]?.urls || {};
            cache[albumKey] = { ts: Date.now(), urls: { ...existing, [qualityKey]: fileUrl } };
            saveCache(cache);
            console.log("[AnimatedCovers] Playing URL:", fileUrl);
            applyVideo(fileUrl);
        } catch (err) {
            console.log("[AnimatedCovers] Error:", String(err));
            if (gen === requestGen) applyVideo(null);
        }
    }
})();
