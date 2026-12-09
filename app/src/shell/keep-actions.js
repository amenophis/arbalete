(() => {
    const session = navigator.mediaSession;
    if (!session || "__arbaleteActions" in session) return;
    const actions = {};
    Object.defineProperty(session, "__arbaleteActions", { value: actions });
    const on = { microphone: true, camera: true };
    const tell = () => {
        if (typeof __arbaleteSession !== "function") return;
        __arbaleteSession(JSON.stringify({
            previous: "previoustrack" in actions,
            next: "nexttrack" in actions,
            microphone: "togglemicrophone" in actions ? on.microphone : null,
            camera: "togglecamera" in actions ? on.camera : null,
            hangup: "hangup" in actions,
        }));
    };
    Object.defineProperty(session, "__arbaleteTell", { value: tell });
    const set = session.setActionHandler.bind(session);
    session.setActionHandler = (action, handler) => {
        set(action, handler);
        if (handler) actions[action] = handler; else delete actions[action];
        if (["previoustrack", "nexttrack", "togglemicrophone", "togglecamera", "hangup"].includes(action)) {
            tell();
        }
    };
    for (const [method, device] of [["setMicrophoneActive", "microphone"], ["setCameraActive", "camera"]]) {
        const original = session[method]?.bind(session);
        if (!original) continue;
        session[method] = (active) => {
            original(active);
            on[device] = active;
            tell();
        };
    }
})()
