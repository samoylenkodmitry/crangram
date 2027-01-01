function installPaymentBridge(config) {
    "use strict";
    const {origin, prefix} = config;
    if (window !== window.top || location.origin !== origin || window.TelegramWebviewProxy) return;
    const bridge = window.cranpose;
    if (!bridge || typeof bridge.postMessage !== "function") return;
    let submitted = false;
    const proxy = {
        postEvent(type, data) {
            if (submitted || type !== "payment_form_submit") return;
            if (window !== window.top || location.origin !== origin) return;
            const raw = typeof data === "string" ? data : JSON.stringify(data);
            if (!raw) return;
            submitted = true;
            bridge.postMessage(prefix + raw);
        }
    };
    Object.defineProperty(window, "TelegramWebviewProxy", {value: Object.freeze(proxy)});
}
