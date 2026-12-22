const vscode = require("vscode");
const { spawn } = require("child_process");
const path = require("path");

let panel;
let timer;
let current;
// The source files the compiler named in the last diagram. The webview may only ask to open these.
let knownPaths = new Set();

function activate(context) {
  context.subscriptions.push(
    vscode.commands.registerCommand("cadlo.showDiagram", () => showDiagram(context)),
    vscode.workspace.onDidChangeTextDocument((event) => {
      if (!panel || !current) {
        return;
      }
      if (event.document.uri.toString() !== current.toString()) {
        return;
      }
      scheduleRefresh();
    }),
    vscode.workspace.onDidSaveTextDocument((document) => {
      if (panel && current && document.uri.toString() === current.toString()) {
        refresh();
      }
    })
  );
}

function deactivate() {
  if (timer) {
    clearTimeout(timer);
  }
}

async function showDiagram(context) {
  const editor = vscode.window.activeTextEditor;
  if (!editor || editor.document.languageId !== "cadlo") {
    vscode.window.showErrorMessage("Open a Cadlo source file to draw its diagram.");
    return;
  }
  current = editor.document.uri;
  if (!panel) {
    panel = vscode.window.createWebviewPanel(
      "cadloDiagram",
      "Cadlo diagram",
      vscode.ViewColumn.Beside,
      { enableScripts: true, retainContextWhenHidden: true }
    );
    panel.onDidDispose(() => {
      panel = undefined;
    });
    panel.webview.onDidReceiveMessage((message) => {
      if (message.type === "reveal") {
        reveal(message.location);
      }
    });
    context.subscriptions.push(panel);
  } else {
    panel.reveal(vscode.ViewColumn.Beside);
  }
  await refresh();
}

function scheduleRefresh() {
  if (timer) {
    clearTimeout(timer);
  }
  timer = setTimeout(() => {
    refresh();
  }, 250);
}

async function refresh() {
  if (!panel || !current) {
    return;
  }
  const document = await vscode.workspace.openTextDocument(current);
  if (document.uri.scheme !== "file") {
    panel.webview.html = errorHtml("Save the Cadlo file before drawing a diagram.");
    return;
  }
  try {
    const payload = await runDiagram(document);
    knownPaths = collectPaths(payload);
    panel.webview.html = diagramHtml(payload);
  } catch (error) {
    panel.webview.html = errorHtml(String(error.message || error));
  }
}

function runDiagram(document) {
  const executable = cadloPath();
  const args = ["diagram", document.uri.fsPath, "--json", "--stdin"];
  return new Promise((resolve, reject) => {
    const child = spawn(executable, args, { cwd: path.dirname(document.uri.fsPath) });
    let stdout = "";
    let stderr = "";
    child.stdout.on("data", (chunk) => {
      stdout += chunk;
    });
    child.stderr.on("data", (chunk) => {
      stderr += chunk;
    });
    child.on("error", (error) => {
      reject(
        new Error(
          `Could not run ${executable}. Set cadlo.executablePath to the Cadlo compiler. ${error.message}`
        )
      );
    });
    child.on("close", (code) => {
      if (code !== 0) {
        reject(new Error(stderr.trim() || `cadlo diagram exited with ${code}`));
        return;
      }
      try {
        resolve(JSON.parse(stdout));
      } catch (error) {
        reject(error);
      }
    });
    child.stdin.end(document.getText());
  });
}

function cadloPath() {
  const configured = vscode.workspace.getConfiguration("cadlo").get("executablePath");
  if (configured) {
    return configured;
  }
  return process.platform === "win32" ? "cadlo.exe" : "cadlo";
}

function collectPaths(payload) {
  const paths = new Set();
  for (const view of payload.views || []) {
    for (const node of view.nodes || []) {
      if (node.location && !node.location.bundled && typeof node.location.path === "string") {
        paths.add(node.location.path);
      }
    }
  }
  return paths;
}

async function reveal(location) {
  // The message comes from the webview, so open only a file the compiler reported.
  if (
    !location ||
    location.bundled ||
    typeof location.path !== "string" ||
    !knownPaths.has(location.path)
  ) {
    return;
  }
  const uri = vscode.Uri.file(location.path);
  const document = await vscode.workspace.openTextDocument(uri);
  const editor = await vscode.window.showTextDocument(document, vscode.ViewColumn.One);
  const start = new vscode.Position(Math.max(location.line - 1, 0), Math.max(location.column - 1, 0));
  const end = new vscode.Position(
    Math.max((location.endLine || location.line) - 1, 0),
    Math.max((location.endColumn || location.column) - 1, 0)
  );
  editor.selection = new vscode.Selection(start, end);
  editor.revealRange(new vscode.Range(start, end), vscode.TextEditorRevealType.InCenter);
}

function diagramHtml(payload) {
  const views = payload.views || [];
  const options = views
    .map(
      (view, index) =>
        `<option value="${index}">${escapeHtml(view.name)} (${escapeHtml(view.kind)})</option>`
    )
    .join("");
  const encoded = JSON.stringify(payload).replace(/</g, "\\u003c");
  const nonce = require("crypto").randomBytes(16).toString("hex");
  return `<!DOCTYPE html>
<html>
<head>
  <meta charset="utf-8">
  <meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; script-src 'nonce-${nonce}';">
  <style>
    body { margin: 0; font-family: sans-serif; background: #fff; color: #1f1f1f; }
    header { display: flex; gap: 12px; align-items: center; padding: 8px 12px; border-bottom: 1px solid #ddd; }
    #view { flex: 1; overflow: auto; padding: 8px; }
    svg { max-width: 100%; height: auto; }
    [data-id], [data-view] { cursor: pointer; }
    [data-view]:focus-visible { outline: 2px solid #245747; outline-offset: 3px; }
  </style>
</head>
<body>
  <header>
    <strong>${escapeHtml(payload.block || "Diagram")}</strong>
    <select id="views">${options}</select>
    <button id="overview" type="button">Back to block diagram</button>
  </header>
  <div id="view"></div>
  <script nonce="${nonce}">
    const vscode = acquireVsCodeApi();
    const payload = ${encoded};
    const view = document.getElementById("view");
    const select = document.getElementById("views");
    const overview = document.getElementById("overview");
    function show(index) {
      const current = payload.views[index];
      select.value = String(index);
      overview.hidden = index === 0 || payload.views[0]?.kind !== "blocks";
      view.innerHTML = current ? current.svg : "";
      view.querySelectorAll("[data-id]").forEach((node) => {
        node.addEventListener("click", (event) => {
          event.stopPropagation();
          const match = (current.nodes || []).find((item) => item.id === node.getAttribute("data-id"));
          if (match) {
            vscode.postMessage({ type: "reveal", location: match.location });
          }
        });
      });
      view.querySelectorAll("[data-view]").forEach((node) => {
        const open = (event) => {
          event.preventDefault();
          event.stopPropagation();
          const index = payload.views.findIndex((item) => item.name === node.getAttribute("data-view"));
          if (index >= 0) show(index);
        };
        node.addEventListener("click", open);
        node.addEventListener("keydown", (event) => {
          if (event.key === "Enter" || event.key === " ") open(event);
        });
      });
    }
    select.addEventListener("change", () => show(Number(select.value)));
    overview.addEventListener("click", () => show(0));
    show(0);
  </script>
</body>
</html>`;
}

function errorHtml(message) {
  return `<!DOCTYPE html><html><body style="font-family:sans-serif;padding:16px;white-space:pre-wrap">${escapeHtml(
    message
  )}</body></html>`;
}

function escapeHtml(text) {
  return String(text)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

module.exports = { activate, deactivate };
