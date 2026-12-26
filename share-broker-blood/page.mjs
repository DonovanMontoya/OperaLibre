#!/usr/bin/env node
// Writes broker/page.blood, the page a gift's link opens, from the broker in TypeScript as the servers install it. Run it
// after `share-broker/src/gift-landing.ts` has changed and script/gift_broker_modules.mjs has run. Usage: node page.mjs
import { mkdtempSync, readFileSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { pathToFileURL } from "node:url";
const here = import.meta.dirname, there = mkdtempSync(join(tmpdir(), "page-")); process.on("exit", () => rmSync(there, { recursive: true }));
writeFileSync(join(there, "page.mjs"), JSON.parse(readFileSync(join(here, "../apps/server/src/share_broker_worker.json"))).modules["gift-landing.js"]);
const answer = await (await import(pathToFileURL(join(there, "page.mjs")).href)).giftLandingResponse(), html = await answer.text();
const [, head, style, middle, script, end] = /^([^]*?<style>)([^]*?)(<\/style>[^]*<script>)([^]*)(<\/script>[^]*)$/.exec(html);
const raw = text => { if (text.includes('"##')) throw new Error('The page holds "##, which ends a text in Blood.'); return `r##"${text}"##`; };
const all = Object.fromEntries(answer.headers), policy = all["content-security-policy"]; delete all["content-security-policy"];
writeFileSync(join(here, "broker/page.blood"), `/// The page a gift's link opens in a browser. It is told nothing of the request, so nothing private can stand in it. What a
/// browser runs has to be JavaScript, and it is to the letter what the broker in TypeScript sends. Made by \`page.mjs\` from
/// that one; do not edit it here.
namespace broker

priv const HEAD: str = ${raw(head)}
priv const STYLE: str = ${raw(style)}
priv const MIDDLE: str = ${raw(middle)}
priv const SCRIPT: str = ${raw(script)}
priv const END: str = ${raw(end)}

/// Only this script and this style may run, known by their SHA-256, and neither may talk to anybody.
priv const POLICY: str = ${raw(policy)}

pub fn page() -> Answer {
    let a = plain(200).with("content-security-policy", POLICY)
${Object.entries(all).map(([name, value]) => `    a = (move a).with("${name}", ${raw(value)})`).join("\n")}
    a.body = .Some("$HEAD$STYLE$MIDDLE$SCRIPT$END")
    a
}

test "the policy lets this script and this style run" {
    for part in [SCRIPT, STYLE] { let hash = "'sha256-\${std.enc.base64_str(std.crypto.sha256(part), .Standard)}'"; assert POLICY.contains(hash) }
}
`);
