import { readFileSync } from "node:fs";
import { JSDOM } from "jsdom";

const window = new JSDOM("").window;
globalThis.window = window;
globalThis.document = window.document;
globalThis.CSSStyleSheet = window.CSSStyleSheet;
window.CSSStyleSheet.prototype.replaceSync = function (text) {
  // Match the browser API for the stylesheet capability check in Mermaid.
  for (const rule of text.match(/[^{}]+\{[^{}]*\}/g) ?? []) {
    this.insertRule(rule, this.cssRules.length);
  }
};
const { default: mermaid } = await import("mermaid");
mermaid.initialize({ startOnLoad: false, securityLevel: "strict" });

const { diagrams, renderSmoke = [] } = JSON.parse(readFileSync(0, "utf8"));
const failures = [];
for (const [index, diagram] of diagrams.entries()) {
  try {
    await mermaid.parse(diagram);
  } catch (error) {
    failures.push({ index, error: String(error), diagram });
  }
}
// jsdom does not measure SVG text; provide geometry for this label smoke test.
window.SVGElement.prototype.getBBox = () => ({ x: 0, y: 0, width: 120, height: 20 });
window.SVGElement.prototype.getComputedTextLength = () => 120;
window.HTMLCanvasElement.prototype.getContext = () => ({ measureText: () => ({ width: 120 }) });
for (const [index, diagram] of renderSmoke.entries()) {
  try {
    const { svg } = await mermaid.render(`smoke${index}`, diagram);
    const fragment = JSDOM.fragment(svg);
    if (!fragment.textContent.includes("C4Component 日本語 😀 <img src=x onerror=alert(1)>")) {
      failures.push({ index, error: "text label did not survive the SVG render", svg });
    }
    if (fragment.querySelector("img,[onerror]")) {
      failures.push({ index, error: "text label was interpreted as markup", svg });
    }
  } catch (error) {
    failures.push({ index, error: String(error), diagram });
  }
}
process.stdout.write(JSON.stringify({ count: diagrams.length, rendered: renderSmoke.length, failures }));
process.exitCode = failures.length ? 1 : 0;
