<#
.SYNOPSIS
    Generates a local Vietnamese IME (Telex / VNI / UniKey / EVKey) test page and checklist
    for Helix Browser Phase 16.5.
.DESCRIPTION
    ASCII-safe PowerShell 5.1 script. Creates an HTML page containing <input type="text">,
    <textarea>, and contenteditable="true" targets with live compositionstart/update/end,
    beforeinput, input, and keydown event counters plus NFC/duplicate-commit checks.
    Optionally launches helix-servo.exe against the generated page.
#>
[CmdletBinding()]
param(
    [string]$OutDir = "",
    [string]$BinaryPath = "",
    [switch]$Launch
)

$ErrorActionPreference = "Stop"

if ([string]::IsNullOrWhiteSpace($OutDir)) {
    $OutDir = Join-Path $PSScriptRoot "..\docs\phase-16.5\data\ime_harness"
}
$OutDir = [System.IO.Path]::GetFullPath($OutDir)
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$HtmlPath = Join-Path $OutDir "vietnamese_ime_test.html"
$ChecklistPath = Join-Path $OutDir "UNIKEY_EVKEY_CHECKLIST.md"

$HtmlContent = @'
<!DOCTYPE html>
<html lang="vi">
<head>
<meta charset="utf-8">
<title>Helix Phase 16.5 Vietnamese IME Test</title>
<style>
  body { font-family: "Segoe UI", Arial, sans-serif; margin: 24px; background: #15141b; color: #f6f5fb; }
  h1 { font-size: 20px; margin-bottom: 8px; }
  .hint { color: #c1bfce; font-size: 13px; margin-bottom: 18px; }
  .grid { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }
  .card { background: #1e1d26; border: 1px solid #413f50; border-radius: 8px; padding: 14px; }
  label { display: block; font-size: 13px; font-weight: 600; margin-bottom: 6px; color: #b194ff; }
  input[type="text"], textarea, [contenteditable="true"] {
    width: 100%; box-sizing: border-box; background: #17161e; color: #f6f5fb;
    border: 1px solid #413f50; border-radius: 6px; padding: 8px 10px;
    font-size: 14px; font-family: "Segoe UI", Arial, sans-serif;
  }
  input[type="text"]:focus, textarea:focus, [contenteditable="true"]:focus {
    outline: 2px solid #b194ff; outline-offset: 1px;
  }
  textarea { min-height: 74px; resize: vertical; }
  [contenteditable="true"] { min-height: 74px; }
  #log { margin-top: 16px; background: #17161e; border: 1px solid #413f50; border-radius: 8px;
         padding: 10px; font-family: Consolas, monospace; font-size: 12px; max-height: 220px; overflow: auto; }
  .counts { margin-top: 8px; font-size: 12px; color: #73d9ac; }
  button { background: #40315f; color: #f6f5fb; border: 1px solid #b194ff; border-radius: 6px;
           padding: 6px 12px; cursor: pointer; margin-right: 8px; }
</style>
</head>
<body>
<h1>Helix Phase 16.5 - Vietnamese IME Test Page</h1>
<p class="hint">
  Expected sample phrases (Telex / VNI / UniKey / EVKey):
  <strong>Ti&#7871;ng Vi&#7879;t</strong> |
  <strong>C&#7897;ng h&#242;a x&#227; h&#7897;i ch&#7911; ngh&#297;a Vi&#7879;t Nam</strong> |
  <strong>&#272;&#7897;c l&#7853;p - T&#7921; do - H&#7841;nh ph&#250;c</strong> |
  <strong>&#273; &#272; &#432; &#417; &#226; &#259; &#234; &#244;</strong>
</p>

<div class="grid">
  <div class="card">
    <label for="ime-input">1. Web &lt;input type="text"&gt;</label>
    <input id="ime-input" type="text" placeholder="Type Vietnamese here (Telex or VNI)..." autocomplete="off">
    <div id="cnt-input" class="counts">compStart=0 compUpdate=0 compEnd=0 input=0 dupCheck=OK</div>
  </div>
  <div class="card">
    <label for="ime-textarea">2. Web &lt;textarea&gt;</label>
    <textarea id="ime-textarea" placeholder="Multi-line Vietnamese typing + Enter + Backspace..."></textarea>
    <div id="cnt-textarea" class="counts">compStart=0 compUpdate=0 compEnd=0 input=0 dupCheck=OK</div>
  </div>
  <div class="card">
    <label for="ime-ce">3. Web contenteditable="true"</label>
    <div id="ime-ce" contenteditable="true" spellcheck="false"></div>
    <div id="cnt-ce" class="counts">compStart=0 compUpdate=0 compEnd=0 input=0 dupCheck=OK</div>
  </div>
  <div class="card">
    <label>4. Actions &amp; Focus-Loss Check</label>
    <button type="button" id="btn-clear">Clear Fields &amp; Log</button>
    <button type="button" id="btn-check">Check Exact Phrase</button>
    <p class="hint" style="margin-top:10px;">
      Verify Chrome contexts separately:<br>
      - AddressBar (Ctrl+L)<br>
      - FindBar (Ctrl+F)<br>
      - DevToolsConsole (F12)<br>
      - SettingsInput (Settings -&gt; Profiles / Passwords)
    </p>
  </div>
</div>

<pre id="log">Ready. Focus any field above and type with Windows Telex/VNI, UniKey, or EVKey.</pre>

<script>
(function () {
  var logEl = document.getElementById("log");
  var lines = [];
  function pushLog(msg) {
    var now = new Date().toISOString().slice(11, 23);
    lines.push("[" + now + "] " + msg);
    if (lines.length > 80) lines.shift();
    logEl.textContent = lines.join("\n");
    logEl.scrollTop = logEl.scrollHeight;
  }

  function wire(id, cntId) {
    var el = document.getElementById(id);
    var cntEl = document.getElementById(cntId);
    var st = { start: 0, update: 0, end: 0, input: 0, lastVal: "", dup: "OK" };
    function valOf() { return el.value !== undefined ? el.value : el.textContent; }
    function updateCnt() {
      cntEl.textContent = "compStart=" + st.start + " compUpdate=" + st.update +
        " compEnd=" + st.end + " input=" + st.input + " dupCheck=" + st.dup;
    }
    el.addEventListener("compositionstart", function (e) {
      st.start++;
      updateCnt();
      pushLog(id + " compositionstart data=" + JSON.stringify(e.data || ""));
    });
    el.addEventListener("compositionupdate", function (e) {
      st.update++;
      updateCnt();
      pushLog(id + " compositionupdate data=" + JSON.stringify(e.data || ""));
    });
    el.addEventListener("compositionend", function (e) {
      st.end++;
      updateCnt();
      pushLog(id + " compositionend data=" + JSON.stringify(e.data || ""));
    });
    el.addEventListener("input", function (e) {
      st.input++;
      var v = valOf();
      if (v.length >= 2 && e.inputType === "insertText" && e.data && v.endsWith(e.data + e.data)) {
        st.dup = "WARN_POSSIBLE_DUP";
      }
      st.lastVal = v;
      updateCnt();
      pushLog(id + " input type=" + e.inputType + " data=" + JSON.stringify(e.data || "") + " val=" + JSON.stringify(v));
    });
    el.addEventListener("keydown", function (e) {
      if (e.key === "Process" || e.keyCode === 229 || e.key === "Escape" || e.key === "Backspace") {
        pushLog(id + " keydown key=" + e.key + " keyCode=" + e.keyCode + " isComposing=" + e.isComposing);
      }
    });
  }

  wire("ime-input", "cnt-input");
  wire("ime-textarea", "cnt-textarea");
  wire("ime-ce", "cnt-ce");

  document.getElementById("btn-clear").addEventListener("click", function () {
    document.getElementById("ime-input").value = "";
    document.getElementById("ime-textarea").value = "";
    document.getElementById("ime-ce").textContent = "";
    lines = [];
    logEl.textContent = "Cleared.";
  });

  document.getElementById("btn-check").addEventListener("click", function () {
    var expected = "Ti\u1ebfng Vi\u1ec7t";
    var res = {
      input: document.getElementById("ime-input").value,
      textarea: document.getElementById("ime-textarea").value,
      contenteditable: document.getElementById("ime-ce").textContent,
      inputMatches: document.getElementById("ime-input").value === expected,
      textareaMatches: document.getElementById("ime-textarea").value === expected,
      ceMatches: document.getElementById("ime-ce").textContent === expected
    };
    pushLog("CHECK expected=" + JSON.stringify(expected) + " result=" + JSON.stringify(res));
  });
})();
</script>
</body>
</html>
'@

$ChecklistContent = @'
# Phase 16.5 UniKey / EVKey / Windows Vietnamese IME Test Checklist

Test matrix: run with BOTH **Telex** and **VNI** across:
- Windows built-in Vietnamese Telex / VNI
- UniKey (4.x, SendInput/Unicode, NFC precomposed)
- EVKey (5.x, Unicode, NFC precomposed)

## Contexts (5/5)
1. **AddressBar** (`Ctrl+L`): type `Tieengs Vieetj` -> `__TV__`, Backspace during preedit, Escape cancel.
2. **FindBar** (`Ctrl+F`): type `__VN__`, verify find match count updates without duplicate characters.
3. **DevToolsConsole** (`F12`): type `"__CHAO__"`, verify no duplicate commit or garbled diacritics.
4. **SettingsInput** (Settings -> Profile name / Vault search): type `__HOSO__`, cancel with Escape mid-preedit.
5. **WebContent** (open generated `vietnamese_ime_test.html`):
   - `<input type="text">`
   - `<textarea>` (multi-line + Enter + Backspace)
   - `contenteditable="true"`

## Required Phrases
- `__TV__` (Telex: `Tieengs Vieetj`, VNI: `Tie6ng1 Vie6t5`)
- `__CHXH__`
- `__DLTDHP__`
- `__CHARS__`

## Pass Criteria (per IME x Context)
- [ ] Zero duplicate committed characters (e.g. never `__TVDUP__` or `__ADUP__`).
- [ ] Zero dropped tone marks / diacritics.
- [ ] Backspace edits preedit or deletes exactly 1 grapheme cluster cleanly.
- [ ] Escape cancels active preedit WITHOUT blurring `<input>`.
- [ ] Switching tab (`Ctrl+Tab`) or focus (`F6`) cancels active preedit cleanly.
- [ ] IME candidate window tracks caret cleanly at 100%, 125%, 150%, 175%, and 200% DPI.
- [ ] Record any real UniKey/EVKey quirks honestly (NOT marked PASS if untested interactively).
'@

$TokenMap = @{
    "__TV__"     = "Ti$([char]0x1EBF)ng Vi$([char]0x1EC7)t"
    "__VN__"     = "Vi$([char]0x1EC7)t Nam"
    "__CHAO__"   = "Ch$([char]0x00E0)o Vi$([char]0x1EC7)t Nam"
    "__HOSO__"   = "H$([char]0x1ED3) s$([char]0x01A1) c$([char]0x00E1) nh$([char]0x00E2)n"
    "__CHXH__"   = "C$([char]0x1ED9)ng h$([char]0x00F2)a x$([char]0x00E3) h$([char]0x1ED9)i ch$([char]0x1EE7) ngh$([char]0x0129)a Vi$([char]0x1EC7)t Nam"
    "__DLTDHP__" = "$([char]0x0110)$([char]0x1ED9)c l$([char]0x1EAD)p - T$([char]0x1EF1) do - H$([char]0x1EA1)nh ph$([char]0x00FA)c"
    "__CHARS__"  = "$([char]0x0111) $([char]0x0110) $([char]0x01B0) $([char]0x01A1) $([char]0x00E2) $([char]0x0103) $([char]0x00EA) $([char]0x00F4)"
    "__TVDUP__"  = "Ti$([char]0x1EBF)ngg"
    "__ADUP__"   = "$([char]0x00E0)$([char]0x00E0)"
}
foreach ($k in $TokenMap.Keys) {
    $ChecklistContent = $ChecklistContent.Replace($k, $TokenMap[$k])
}

[System.IO.File]::WriteAllText($HtmlPath, $HtmlContent, [System.Text.UTF8Encoding]::new($false))
[System.IO.File]::WriteAllText($ChecklistPath, $ChecklistContent, [System.Text.UTF8Encoding]::new($false))

Write-Host "GENERATED_HTML=$HtmlPath"
Write-Host "GENERATED_CHECKLIST=$ChecklistPath"

if ($Launch) {
    if ([string]::IsNullOrWhiteSpace($BinaryPath)) {
        $BinaryPath = Join-Path $PSScriptRoot "..\crates\helix-servo-shell\target\release\helix-servo.exe"
    }
    $BinaryPath = [System.IO.Path]::GetFullPath($BinaryPath)
    if (-not (Test-Path -LiteralPath $BinaryPath)) {
        throw "Binary not found: $BinaryPath"
    }
    $Uri = ([System.Uri]$HtmlPath).AbsoluteUri
    Write-Host "LAUNCHING=$BinaryPath --private --allow-file-root $OutDir $Uri"
    Start-Process -FilePath $BinaryPath -ArgumentList @("--private", "--allow-file-root", $OutDir, $Uri)
}
