(() => {
    const hand = (media) => {
        if (!media.isConnected) {
            document.dispatchEvent(new FocusEvent("arbalete-media", { relatedTarget: media }));
        }
    };
    const play = HTMLMediaElement.prototype.play;
    HTMLMediaElement.prototype.play = function () {
        hand(this);
        return play.apply(this, arguments);
    };
    // A call's voices may play from a stream given to an element that plays it by itself.
    const source = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "srcObject");
    Object.defineProperty(HTMLMediaElement.prototype, "srcObject", { ...source, set(stream) {
        hand(this);
        source.set.call(this, stream);
    } });
    if (typeof AudioNode === "undefined") return;
    const watched = new WeakSet();
    const running = new Set();
    const update = (context) => {
        const before = running.size > 0;
        if (context.state === "running") running.add(context); else running.delete(context);
        if (before !== running.size > 0) {
            document.dispatchEvent(new Event(running.size ? "arbalete-audio-on" : "arbalete-audio-off"));
        }
    };
    const connect = AudioNode.prototype.connect;
    AudioNode.prototype.connect = function (target) {
        const context = this.context;
        if (target instanceof AudioDestinationNode && context instanceof AudioContext
            && !watched.has(context)) {
            watched.add(context);
            context.addEventListener("statechange", () => update(context));
            update(context);
        }
        return connect.apply(this, arguments);
    };
})()
