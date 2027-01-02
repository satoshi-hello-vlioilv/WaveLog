/* 自己診断（環境変数 WAVELOG_SELFTEST=結果のファイル で起動したときだけ、窓が画面に流し込む・§9.544）。
   本物の WebView の中から、ブラウザ版と同じに動くかを確かめて /__desktop/selftest へ送る。窓は結果を書いて終わる。
   調べること: 起動が終わる・画面・部品・連結した CSS・API・404/400・大きな日本語の本文・
   日本語の問い合わせ・40本同時・安全な文脈（クリップボード）・保存領域・端末の控え（§9.545）・保存（1つの画面で1本）と
   印刷の書類の組み立て（§9.551）・窓の版とショートカット（§9.552）・速さ。印刷の窓とファイルを選ぶ窓は人が操作する窓なので、ここでは開かない（実機で確かめる）。 */
(async () => {
  const res = [];
  const ok = (name, cond, info = "") => res.push({ name, ok: !!cond, info: String(info).slice(0, 300) });
  const t0 = performance.now();
  const sleep = (ms) => new Promise((done) => setTimeout(done, ms));
  const get = async (url, opt) => { const r = await fetch(url, opt); return { r, by: r.headers.get("X-WaveLog-By"), text: await r.text() }; };
  const json = (method, body) => ({ method, headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });
  try {
    // 1) 起動が終わる（起動の覆いが外れる＝画面のJSが全部読めて、一覧まで組み上がった）
    const end = performance.now() + 60000;
    while (document.documentElement.classList.contains("app-booting") && performance.now() < end) await sleep(200);
    ok("起動が終わる（起動の覆いが外れる）", !document.documentElement.classList.contains("app-booting"),
       ((performance.now() - t0) / 1000).toFixed(1) + " 秒");
    ok("画面の題（Rust が作った HTML）", /測定伝送システム/.test(document.title), document.title);
    ok("画面のJSが動いている（WL・記録の層）", typeof WL === "object" && WL.records && typeof WL.records.reliableAll === "function");

    // 2) 振り分け
    const js = await get("/static/js/core/base.js?t=selftest");
    ok("部品は Rust が返す（長く使い回す）", js.by === "shell" && js.r.ok && /immutable/.test(js.r.headers.get("Cache-Control") || ""), js.by);
    const page = await get("/");
    ok("画面は Rust が作る（§9.645）", page.by === "rust" && page.r.ok, page.by);
    const css = await get("/css/app.css?t=selftest");
    ok("連結した CSS は Rust が作る（§9.644）", css.by === "rust" && css.r.ok && css.text.length > 10000, `${css.by} ${css.text.length}字`);

    // 3) API
    const b = await get("/api/build");
    ok("Rust の API が答える（/api/build）", b.r.ok && b.by === "rust" && JSON.parse(b.text).version, b.text.slice(0, 80));
    const am = await get("/api/access-mode");
    ok("モードと PC 名が答えられる（/api/access-mode・§9.808）", am.r.ok && am.by === "rust" && JSON.parse(am.text).pcName && JSON.parse(am.text).mode, am.text.slice(0, 80));
    const ch = await get("/api/changelog");
    ok("大きな答え（更新履歴）が欠けずに届く", ch.r.ok && JSON.parse(ch.text) && ch.text.length > 100000, ch.text.length + " 字");
    const nf = await get("/api/no-such-route");
    ok("無いところは 404（理由が日本語で届く）", nf.by === "rust" && nf.r.status === 404 && /ありません/.test(JSON.parse(nf.text).error), `${nf.by} ${nf.r.status}`);
    const bad = await get("/api/measurement/backup", json("POST", {}));
    const why = (JSON.parse(bad.text).error || "");
    ok("断りの理由が日本語で届く（測定の保存・400）", bad.by === "rust" && bad.r.status === 400 && /必須/.test(why), why);

    // 4) 大きな日本語の本文（約 460KB・15.3万字）が往復する——端末の控えの設定へ重ねて読み戻す
    const big = "汚れ位置・発見設備".repeat(17000);
    const put = await get("/api/terminal/settings", json("POST", { values: { wlSelftestBigV1: big } }));
    const readBig = async () => {
      const x = await get("/api/terminal/settings"), b = JSON.parse(x.text), v = (b.values || {}).wlSelftestBigV1;
      return { good: v === big, say: `${x.r.status} ${v == null ? `値なし（${b.error || `ほかの値 ${Object.keys(b.values || {}).length}件・番号 ${b.rev}`}）` : v.length}` };
    };
    const back = await readBig();
    // 合否は1回目だけで決める。だめだったときは、読めなかったのか・消えたのかが分かるように、理由と読み直した結果も残す（§9.925）
    let why2 = "";
    if (!back.good) { await sleep(1500); why2 = ` → 1.5秒後 ${(await readBig()).say}`; }
    ok("約 460KB の日本語の本文が往復する", put.r.ok && back.good, `書込 ${put.r.status} ${put.r.ok ? "" : put.text.slice(0, 120)}/ 読み戻し ${back.say}${why2}`);
    await get("/api/terminal/settings", json("POST", { values: { wlSelftestBigV1: null } }));

    // 5) 日本語の問い合わせ文字（受け取った設備名をそのまま答えに書く口で見る）
    const q = await get("/api/measurement/context?equipment=" + encodeURIComponent("無い設備・日本語"));
    ok("日本語の問い合わせ文字が化けずに届く", q.by === "rust" && q.r.ok && q.text.length > 100
       && JSON.parse(q.text).diagnostics.matches["設備マスタ_最大条数"].equipment === "無い設備・日本語", q.text.slice(0, 80));

    // 6) 同時の問い合わせが混ざらない
    const paths = Array.from({ length: 40 }, (_, i) => (i % 2 ? "/api/access-mode" : "/static/js/core/base.js?t=p" + i));
    const all = await Promise.all(paths.map((p) => get(p)));
    ok("40 本同時でも、それぞれの答えが届く", all.every((x, i) => x.r.ok && (i % 2 ? JSON.parse(x.text).mode : x.by === "shell")));

    // 6b) バイナリの本文（版の ZIP と同じ十数MB・§9.615）。画面はバイト列で送る（master-update.js）。
    //     メモリ上の File／Blob で何バイト届くかも添える（2026-10-21 の CI ではどれも全部届いた。利用者の窓で0バイトに
    //     なったのは、ファイルを選ぶ窓で選んだディスクの File。それはここでは作れない）。
    const zipLike = new Uint8Array(16 * 1024 * 1024).map((_, i) => (i < 2 ? [0x50, 0x4b][i] : i & 255));
    const echo = async (body) => JSON.parse((await get("/__desktop/echo", { method: "POST", headers: { "Content-Type": "application/zip" }, body })).text);
    const asBytes = await echo(zipLike.buffer);
    const asBlob = await echo(new Blob([zipLike]));
    const asFile = await echo(new File([zipLike], "WaveLog-main.zip", { type: "application/zip" }));
    ok("16MB のバイト列の本文が欠けずに届く（版を置く）", asBytes.bytes === zipLike.length && asBytes.head === "504b0203",
       `バイト列 ${asBytes.bytes}・Blob ${asBlob.bytes}・File ${asFile.bytes}（送った ${zipLike.length}）`);

    // 7) 安全な文脈・保存領域
    ok("安全な文脈（クリップボードへ写せる）", window.isSecureContext && !!(navigator.clipboard && navigator.clipboard.writeText),
       `isSecureContext=${window.isSecureContext}`);
    localStorage.setItem("wlSelftestV1", "1");
    ok("localStorage が使える", localStorage.getItem("wlSelftestV1") === "1");
    localStorage.removeItem("wlSelftestV1");
    const idb = await new Promise((done) => { const r = indexedDB.open("wlSelftest", 1); r.onsuccess = () => { r.result.close(); done(true); }; r.onerror = () => done(false); });
    ok("IndexedDB が使える", idb);

    // 8) 端末の控え（§9.545）: 記録が控えへ届き、消した印も残る
    const rec = await WL.records.terminalReconciled();
    ok("端末の控えと突き合わせられる", WL.terminalStore.enabled() && rec && !rec.error && !rec.skipped, JSON.stringify(rec));
    const id = "selftest-" + Date.now();
    await WL.records.reliablePut({ id, status: "編集中", updatedAt: new Date().toISOString(), basic: { lotNo: "SELFTEST" }, measurements: {} });
    let seen = false;
    for (let i = 0; i < 25 && !seen; i++) { await sleep(200); seen = JSON.parse((await get("/api/terminal/records")).text).items.some((x) => x.id === id); }
    ok("保存した記録が端末の控えへ届く", seen);
    await WL.records.reliableDelete(id);
    let gone = false;
    for (let i = 0; i < 25 && !gone; i++) { await sleep(200); gone = JSON.parse((await get("/api/terminal/records")).text).items.some((x) => x.id === id && x.deletedAt); }
    ok("消した記録は控えに「消した印」が残る", gone);

    // 10) 保存（ダウンロード・§9.551）。窓は自己診断のときだけ保存を記録し、/__desktop/downloads で答える
    const saved = async (match, ms = 20000) => {
      const end = performance.now() + ms;
      while (performance.now() < end) {
        const f = (await (await fetch("/__desktop/downloads")).json()).find((x) => x.state === "finished" && match(x));
        if (f) return f;
        await sleep(200);
      }
      return null;
    };
    //   保存の答えは画面の WL.base.saveFrom（fetch → Blob → a[download]・CSV・フィルタ・列の設定・ログ・Excel が通る1箇所）。
    //   **1つの画面で落とすのは1本だけ**——窓（WebView2）は人の操作なしに続けて2本目以降を落とすと止める（§9.551 で実測:
    //   1本目はどの形でも届き、2本目は Blob でも止まった）。現場では押すたびに人の操作が入る（2回目は実機で確かめる）。
    const named = await WL.base.saveFrom("/api/roll-master/export", "export.xlsx");
    const s2 = await saved((r) => r.url.startsWith("blob:"));
    ok("保存: 中身が返す Excel（日本語の名前）が、画面の保存の道（saveFrom）で名前どおり・中身どおりに届く",
       s2 && s2.success && s2.head === "504b0304" && /ロールマスタ.*\.xlsx$/.test(s2.path || "") && /^ロールマスタ_.*\.xlsx$/.test(named),
       JSON.stringify({ named, s2 }));

    // 11) 印刷の書類の組み立て（帳票は見えない iframe へ書いて刷る・report-dashboard の rpPrintFrame と同じ形）
    const fr = document.createElement("iframe");
    fr.style.cssText = "position:fixed;left:-10000px;top:0;width:210mm;height:297mm";
    document.body.append(fr);
    const hrefs = [...document.querySelectorAll('link[rel="stylesheet"]')].map((l) => l.getAttribute("href")).filter(Boolean);
    const d = fr.contentDocument;
    d.open();
    d.write(`<!doctype html><html lang="ja"><head><meta charset="utf-8">${hrefs.map((h) => `<link rel="stylesheet" href="${h}">`).join("")}`
      + `<style>@page{size:A4 portrait;margin:8mm}</style></head><body class="rp-print-doc"><div class="rp-page">印刷の試し</div></body></html>`);
    d.close();
    const links = [...d.querySelectorAll('link[rel="stylesheet"]')];
    const loaded = await new Promise((done) => {
      let left = links.length;
      if (!left) return done(0);
      const t = setTimeout(() => done(links.length - left), 10000);
      links.forEach((l) => {
        l.addEventListener("load", () => { if (--left === 0) { clearTimeout(t); done(links.length); } });
        l.addEventListener("error", () => { clearTimeout(t); done(-1); });
      });
    });
    const w = fr.contentWindow;
    const teal = w.getComputedStyle(d.documentElement).getPropertyValue("--teal").trim();
    ok("印刷: 帳票の書類（見えない iframe）が画面と同じ CSS で組み上がり、print を呼べる",
       links.length > 0 && loaded === links.length && teal !== "" && typeof w.print === "function" && "onafterprint" in w,
       `CSS ${loaded}/${links.length} 本・--teal=${teal}`);
    fr.remove();

    // 12) 窓の版とショートカット（§9.552）。窓が作ったコミットを業務の側（Rust）が名乗り、ショートカットは業務の側（Rust）が
    //     Windows の部品で作って読み戻す（作る名前は自己診断の専用・CI の使い捨ての机に置いたまま終わる）
    const bi = JSON.parse((await get("/api/build")).text);
    const info = await (await fetch("/__desktop/info")).json();
    ok("窓の版: 窓を作ったコミットを業務の側（Rust）が名乗る", bi.shell === "desktop" && !!bi.shellCommit && String(info.commit || "").startsWith(bi.shellCommit),
       `窓 ${bi.shellCommit} / 配ってある窓 ${bi.shellPlaced || "（名乗りなし）"} / 違う=${bi.restartNeeded}`);
    // 入口（§9.554）: 窓として動いているのは版ごとの写し（共有の exe・入口から起こしても、写しへ渡っている）
    ok("入口: 窓は この PC の版ごとの写しで動いている（共有の exe を掴まない）",
       !/Windows/.test(navigator.userAgent) || /\\WaveLog\\desktop\\[^\\]+\\WaveLog\.exe$/i.test(info.exe || ""),
       `動いている exe ${info.exe} / 入口 ${info.entry}`);
    const lnkName = "WaveLog自己診断";
    if (/Windows/.test(navigator.userAgent)) {
      const mk = await get("/api/app/shortcut", json("POST", { name: lnkName, icon: "", overwrite: true }));
      const st = JSON.parse((await get("/api/app/shortcut?name=" + encodeURIComponent(lnkName))).text);
      ok("ショートカット: Windows の部品で作り、読み戻した行き先が入口の exe（自分の物と分かる・§9.554）",
         mk.r.ok && st.exists && st.mine && !st.legacy && /\\WaveLog\\desktop\\WaveLog\.exe$/i.test(st.linkTarget || ""),
         `${mk.r.status} ${mk.text.slice(0, 120)} → ${st.linkTarget}`);
    } else {
      ok("ショートカット: 測っていない（.lnk は Windows でだけ作る）", true, navigator.userAgent);
    }

    // 9) 速さ（参考）: 業務の口と画面の部品へ 30 回ずつの平均（ミリ秒）
    const avg = async (url) => { const s = performance.now(); for (let i = 0; i < 30; i++) await (await fetch(url)).arrayBuffer(); return (performance.now() - s) / 30; };
    const api = await avg("/api/access-mode"), sh = await avg("/static/js/core/base.js?t=speed");
    ok("問い合わせの速さ（参考）", api < 300, `業務の口 ${api.toFixed(1)}ms / 画面の部品 ${sh.toFixed(1)}ms`);
  } catch (e) {
    ok("例外", false, e && (e.stack || e.message || e));
  }
  const body = JSON.stringify({ ok: res.every((r) => r.ok), elapsed_ms: Math.round(performance.now() - t0), ua: navigator.userAgent, results: res });
  await fetch("/__desktop/selftest", { method: "POST", headers: { "Content-Type": "application/json" }, body });
})();
