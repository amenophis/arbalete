self.__arbalete_picture_step ??= (() => {
    let last = Promise.resolve();
    // A step Chromium never answers lets the next ones go after a while.
    const late = () => new Promise((done) => setTimeout(() => done("timed out"), 3000));
    return (step) => (last = last
        .then(() => Promise.race([step(), late()]))
        .catch((error) => `failed: ${error}`));
})();
self.__arbalete_picture_back ??= async () => {
    if (!document.pictureInPictureElement) return "back: none floating";
    for (let tries = 0; document.pictureInPictureElement && tries < 4; tries++) {
        await document.exitPictureInPicture().catch(() => {});
        if (document.pictureInPictureElement) await new Promise((done) => setTimeout(done, 250));
    }
    return document.pictureInPictureElement ? "back: still floating" : "back: taken back";
};

