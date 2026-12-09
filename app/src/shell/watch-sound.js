(() => {
    const frame = Math.random().toString(36).slice(2);
    let told = null;
    // Media the page plays without adding it to its document, handed by HAND_DETACHED, and
    // whether its Web Audio plays to the speakers.
    const detached = new Set();
    let webAudio = false;
    const tell = (audible, content) => {
        if ((!audible && told === null) || typeof __arbaleteSound !== "function") return;
        const metadata = navigator.mediaSession?.metadata;
        const said = JSON.stringify({ frame, audible, content, title: metadata?.title || null,
            artist: metadata?.artist || null, artwork: metadata?.artwork?.at(-1)?.src || null });
        if (said === told) return;
        told = said;
        __arbaleteSound(said);
    };
    // Content, worth a player, is what Chromium's Media Session holds: a media element playing
    // with sound for 5 seconds or more, not a short sound, a call's stream or Web Audio.
    const check = () => {
        const playing = [...document.querySelectorAll("video, audio"), ...detached]
            .filter((media) => !media.paused && !media.ended && !media.muted && media.volume > 0);
        const content = playing.some((media) => !(media.srcObject instanceof MediaStream)
            && media.duration >= 5);
        tell(webAudio || playing.length > 0, content);
    };
    // Playing media's time updating also catches its Media Session's metadata changing, like a
    // player going to its next track in the same media element.
    const types = ["playing", "pause", "ended", "emptied", "volumechange", "loadedmetadata",
        "timeupdate"];
    for (const type of types) addEventListener(type, check, true);
    for (const [type, on] of [["arbalete-audio-on", true], ["arbalete-audio-off", false]]) {
        document.addEventListener(type, () => { webAudio = on; check(); });
    }
    // A detached media element's events reach neither its document nor its window.
    document.addEventListener("arbalete-media", (event) => {
        const media = event.relatedTarget;
        if (!(media instanceof HTMLMediaElement) || detached.has(media)) return;
        detached.add(media);
        for (const type of types) media.addEventListener(type, check);
    });
    addEventListener("pageshow", check);
    addEventListener("pagehide", () => tell(false));
    check();
})()
