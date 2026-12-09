__arbalete_picture_step(async () => {
    const call = CALL;
    const pictures = self.documentPictureInPicture;
    if (document.pictureInPictureElement || pictures?.window) return "float: floating already";
    const enter = navigator.mediaSession?.__arbaleteActions?.enterpictureinpicture;
    if (call && enter && pictures) {
        enter({ action: "enterpictureinpicture" });
        const shown = () => {
            if (document.hidden) return;
            document.removeEventListener("visibilitychange", shown);
            pictures.window?.close();
        };
        document.addEventListener("visibilitychange", shown);
        return "float: call window asked";
    }
    if (!document.pictureInPictureEnabled) return "float: not enabled";
    const video = [...document.querySelectorAll("video")].find((video) =>
        !video.paused && !video.ended && !video.muted && video.volume > 0
            && video.readyState > 2 && !video.disablePictureInPicture);
    if (!video) {
        const videos = [...document.querySelectorAll("video")].map((video) =>
            `paused ${video.paused}, ended ${video.ended}, muted ${video.muted}, volume ${video.volume}, `
                + `ready ${video.readyState}, disabled ${video.disablePictureInPicture}`);
        return `float: no video playing with sound (page ${document.visibilityState}; ${videos.join("; ")})`;
    }
    await video.requestPictureInPicture();
    const shown = () => {
        if (document.hidden) return;
        document.removeEventListener("visibilitychange", shown);
        if (document.pictureInPictureElement === video) __arbalete_picture_step(__arbalete_picture_back);
    };
    document.addEventListener("visibilitychange", shown);
    return `float: floating (page ${document.visibilityState})`;
})
