((action) => {
    const handler = navigator.mediaSession?.__arbaleteActions?.[action];
    if (handler) return void handler({ action });
    for (const media of document.querySelectorAll("video, audio")) {
        if (action === "pause") media.pause();
        else if (action === "play" && media.paused && !media.ended && media.currentTime > 0) media.play();
    }
})(ACTION)
