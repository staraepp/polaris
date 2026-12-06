// Desktop bridge shim, injected into the web UI by the local server before any
// app script runs. It exposes the same globals the Electron preload does, so
// the UI needs no changes; values come from __POLARIS_TAURI__ (see server.rs).
(() => {
  const cfg = __POLARIS_TAURI__;
  const noop = () => {};
  const unsubscribe = () => noop;
  const asyncNoop = async () => undefined;

  const primary = {
    id: "primary",
    label: "Polaris",
    httpBaseUrl: cfg.httpBaseUrl,
    wsBaseUrl: cfg.wsBaseUrl,
    bootstrapToken: cfg.token,
  };

  const explicit = {
    getAppBranding: () => ({
      baseName: "Polaris",
      stageLabel: "Nightly",
      displayName: "Polaris",
    }),
    getPathForFile: (file) => (file && typeof file.path === "string" ? file.path : ""),
    getClientPlatform: () => cfg.platform,
    getSystemLocale: () => navigator.language || "en-US",
    getLocalEnvironmentBootstraps: () => [primary],
    getLocalEnvironmentBearerToken: async () => cfg.token,
    getLocalEnvironmentEnabled: () => true,
    setLocalEnvironmentEnabled: asyncNoop,
    // The connection catalog lives in the web UI's own storage; an empty
    // catalog keeps the desktop bridge path happy without hiding anything.
    getConnectionCatalog: async () => null,
    setConnectionCatalog: async () => true,
    clearConnectionCatalog: async () => true,
    getWindowFullscreenState: () => Boolean(document.fullscreenElement),
    onWindowFullscreenStateChange: unsubscribe,
    onMenuAction: unsubscribe,
    onTrackpadScrollEnd: unsubscribe,
    onNotificationBadgeClear: unsubscribe,
    onSnapShotEvent: unsubscribe,
    listPendingSnapShots: async () => [],
    setNotificationBadge: asyncNoop,
    getClientSettings: async () => ({}),
    setClientSettings: async () => {},
    openExternal: async (url) => {
      window.open(url, "_blank", "noopener");
    },
    showContextMenu: asyncNoop,
    pickFolder: async () => null,
    pickProjectFavicon: async () => null,
    pickThemeFiles: async () => null,
    setTheme: asyncNoop,
    appActivation: {
      setReady: asyncNoop,
      complete: asyncNoop,
      onRequest: unsubscribe,
    },
  };

  // Anything the UI reaches for that the shell has not implemented yet must
  // not throw. A recursive stub is callable, awaits to undefined, hands back
  // another stub for nested members, and returns a no-op unsubscribe for
  // event listeners.
  const deepStub = () => {
    const target = async () => undefined;
    return new Proxy(target, {
      get(t, prop) {
        // Never look thenable, or `await` would hang on the stub.
        if (prop === "then") return undefined;
        if (prop === "caller" || prop === "arguments" || prop === "prototype") {
          return Reflect.get(t, prop);
        }
        if (prop === Symbol.toPrimitive) return () => "";
        if (prop === "toString") return () => "[polaris-tauri stub]";
        if (prop in t) return t[prop];
        if (typeof prop === "string" && prop.startsWith("on")) return unsubscribe;
        return deepStub();
      },
    });
  };

  const bridge = new Proxy(explicit, {
    get(target, prop) {
      if (prop in target) return target[prop];
      if (typeof prop === "string" && prop.startsWith("on")) return unsubscribe;
      return deepStub();
    },
  });

  if (window.desktopBridge === undefined) window.desktopBridge = bridge;

  // Dev-only call tracing: method names only, never tokens or file contents.
  if (cfg.debug) {
    const trace = (scope, target) =>
      new Proxy(target, {
        get(t, prop) {
          // Nested bridge objects are stubs; wrapping them would flatten
          // their own proxy and lose members like preview.onPointerEvent.
          if (!Object.hasOwn(t, prop)) return t[prop];
          const value = t[prop];
          if (typeof value !== "function") return value;
          return (...args) => {
            const summary = args.map((a) => {
              if (typeof a === "string") return a.length > 80 ? `${a.slice(0, 80)}…` : a;
              if (typeof a === "object" && a !== null)
                return Array.isArray(a) ? `[${a.length}]` : "{…}";
              return String(a);
            });
            console.log(`[bridge] ${scope}.${String(prop)}(${summary.join(", ")})`);
            return value.apply(t, args);
          };
        },
      });
    window.desktopBridge = trace("desktopBridge", window.desktopBridge);
  }
  if (window.polarisBridge === undefined) {
    window.polarisBridge = {
      discordPresence: {
        getState: async () => ({ enabled: false, configured: false, status: "stopped" }),
        setEnabled: async () => ({ enabled: false, configured: false, status: "stopped" }),
      },
      updates: {
        getInvite: async () => ({ hasCode: false, persistent: false }),
        setInvite: async () => ({ hasCode: false, persistent: false }),
      },
    };
  }

  // In dev builds, forward UI errors to the Rust terminal, where they are
  // visible without opening the webview inspector.
  if (cfg.debug) {
    const report = (level, message) => {
      fetch("/__polaris/log", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ level, message }),
      }).catch(noop);
    };
    const describe = (value) => {
      if (typeof value === "string") return value;
      try {
        return JSON.stringify(value);
      } catch {
        return String(value);
      }
    };
    const wrap = (level, original) =>
      function (...args) {
        try {
          report(level, args.map(describe).join(" "));
        } catch {}
        return original.apply(this, args);
      };
    console.error = wrap("error", console.error.bind(console));
    console.warn = wrap("warn", console.warn.bind(console));
    console.log = wrap("log", console.log.bind(console));
    console.info = wrap("info", console.info.bind(console));
    window.addEventListener("error", (event) =>
      report(
        "error",
        `${event.message} @ ${event.filename}:${event.lineno}:${event.colno}\n${
          (event.error && event.error.stack) || ""
        }`,
      ),
    );
    window.addEventListener("unhandledrejection", (event) =>
      report(
        "error",
        `unhandled rejection: ${(event.reason && event.reason.stack) || event.reason}`,
      ),
    );
    // Network trace: which endpoints the UI reaches for and how they answer.
    const originalFetch = window.fetch;
    window.fetch = function (input, init) {
      const url =
        typeof input === "string" ? input : (input && (input.url || input.href)) || String(input);
      const method = (init && init.method) || (input && input.method) || "GET";
      return originalFetch.apply(this, arguments).then(
        (response) => {
          console.log(`[fetch] ${method} ${url} -> ${response.status}`);
          return response;
        },
        (error) => {
          console.log(
            `[fetch] ${method} ${url} failed: ${error && error.message ? error.message : error}`,
          );
          throw error;
        },
      );
    };
    const OriginalWebSocket = window.WebSocket;
    window.WebSocket = class LoggingWebSocket extends OriginalWebSocket {
      constructor(url, protocols) {
        console.log(`[ws] connect ${url}`);
        super(url, protocols);
        this.addEventListener("open", () => console.log(`[ws] open ${url}`));
        this.addEventListener("close", (event) =>
          console.log(`[ws] close ${url} code=${event.code} reason=${event.reason}`),
        );
        this.addEventListener("error", () => console.log(`[ws] error ${url}`));
      }
    };

    const reportScreen = () => {
      const text = (document.body && document.body.innerText ? document.body.innerText : "")
        .replace(/\s+/g, " ")
        .slice(0, 1200);
      report("screen", `${location.href} :: ${text}`);
    };
    setTimeout(reportScreen, 6000);
    setTimeout(reportScreen, 15000);
  }
})();
