/* community-build dashboard page (/community-build): binary, version, state and errfix queue.
 * Plain IIFE using the Lobotomy web dashboard SDK (React + hooks). Calls the plugin's own backend
 * route under /api/plugins/community-build/status; nothing here writes state.
 */
(function () {
  var SDK = window.__LOBOTOMY_PLUGIN_SDK__ || window.__HERMES_PLUGIN_SDK__;
  var PLUGINS = window.__LOBOTOMY_PLUGINS__ || window.__HERMES_PLUGINS__;
  if (!SDK || !PLUGINS) return;
  var React = SDK.React;
  var useState = SDK.hooks.useState;
  var useEffect = SDK.hooks.useEffect;
  var h = React.createElement;
  var API = "/api/plugins/community-build";

  var card = { background: "var(--card, #1a1726)", border: "1px solid var(--border, #302b44)", borderRadius: 10, padding: 14, marginBottom: 12 };
  var btn = { padding: "6px 12px", borderRadius: 7, border: "1px solid var(--border, #4a4366)", background: "var(--primary, #6d4fd6)", color: "#fff", cursor: "pointer", fontSize: 13 };
  var mono = { fontFamily: "ui-monospace, SFMono-Regular, Menlo, monospace", fontSize: 12 };
  var row = { display: "flex", gap: 8, padding: "3px 0", alignItems: "baseline" };
  var dim = { fontSize: 13, opacity: 0.7 };
  var COMMANDS = [
    "community-build status --json",
    "community-build scan --repo OWNER/NAME --json",
    "community-build agent --repo OWNER/NAME"
  ];

  function api(path) {
    return fetch(API + path).then(function (r) {
      return r.json().then(function (body) {
        if (!r.ok) throw new Error(body && body.error ? body.error : "HTTP " + r.status);
        return body;
      });
    });
  }

  function CommunityBuildPage() {
    var _d = useState(null), data = _d[0], setData = _d[1];
    var _e = useState(""), err = _e[0], setErr = _e[1];
    var _b = useState(true), busy = _b[0], setBusy = _b[1];

    function refresh() {
      setBusy(true); setErr("");
      api("/status")
        .then(function (d) { setData(d); })
        .catch(function (e) { setErr(String(e.message || e)); })
        .then(function () { setBusy(false); });
    }

    useEffect(function () { refresh(); }, []);

    var bin = (data && data.binary) || {};
    var st = (data && data.state) || {};
    var ef = (data && data.errfix) || {};

    return h("div", { style: { padding: 18, maxWidth: 1100, margin: "0 auto" } },
      h("div", { style: { display: "flex", alignItems: "center", gap: 12, marginBottom: 14 } },
        h("h1", { style: { fontSize: 22, fontWeight: 600, margin: 0 } }, "Community build"),
        h("span", { style: dim }, "issues and errfix reports -> master-brain plan -> gated PR -> release"),
        h("span", { style: { flex: 1 } }),
        h("button", { style: btn, onClick: refresh, disabled: busy }, busy ? "Refreshing…" : "Refresh")
      ),
      err ? h("div", { style: { ...card, borderColor: "#7f1d1d", color: "#fca5a5" } }, err) : null,
      !data && !err ? h("div", { style: card }, h("span", { style: dim }, "Loading…")) : null,
      data ? h("div", { style: card },
        h("div", { style: row },
          h("span", { style: { fontWeight: 600, color: bin.found ? "#86efac" : "#fca5a5" } }, bin.found ? "binary found" : "binary missing"),
          h("span", { style: mono }, bin.version || bin.error || ""),
          bin.path ? h("span", { style: { ...mono, opacity: 0.7, wordBreak: "break-all" } }, bin.path) : null
        ),
        !bin.found && data.install_hint ? h("div", { style: { ...mono, marginTop: 6, opacity: 0.85, wordBreak: "break-word" } }, data.install_hint) : null,
        h("div", { style: { ...row, marginTop: 8 } },
          h("span", { style: dim }, "state"),
          h("span", { style: mono }, (st.exists ? "" : "not created yet · ") + (st.plans || 0) + " plan(s) · " + (st.records || 0) + " logged action(s)")
        ),
        st.killed ? h("div", { style: { fontSize: 13, color: "#fcd34d", marginTop: 2 } }, "kill switch active — agent passes are stopped") : null,
        h("div", { style: { ...row, marginTop: 2 } },
          h("span", { style: dim }, "errfix queue"),
          h("span", { style: mono }, (ef.exists ? (ef.open || 0) + " open report(s)" : "no report store") + (ef.error ? " · " + ef.error : ""))
        ),
        st.error ? h("div", { style: { fontSize: 13, color: "#fcd34d", marginTop: 2 } }, "state read: " + st.error) : null,
        h("div", { style: { marginTop: 10 } },
          h("div", { style: { fontWeight: 600, marginBottom: 4 } }, "Commands"),
          COMMANDS.map(function (c) {
            return h("div", { key: c, style: { ...mono, padding: "2px 0" } }, c);
          })
        )
      ) : null
    );
  }

  PLUGINS.register("community-build", CommunityBuildPage);
})();
