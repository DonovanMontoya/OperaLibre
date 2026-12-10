import assert from "node:assert/strict";
import test from "node:test";
import React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { LazyViewBoundary } from "../src/LazyViewBoundary.ts";

test("a lazy screen renders normally until its chunk fails", () => {
  const markup = renderToStaticMarkup(
    React.createElement(LazyViewBoundary, null, React.createElement("p", null, "Settings"))
  );
  assert.equal(markup, "<p>Settings</p>");
});

test("a failed chunk is replaced by a reload notice instead of unmounting the app", () => {
  let reloads = 0;
  const boundary = new LazyViewBoundary({ children: React.createElement("p", null, "Settings"), reload: () => { reloads += 1; } });
  boundary.state = LazyViewBoundary.getDerivedStateFromError();
  const notice = boundary.render() as React.ReactElement<{ role: string; children: React.ReactElement<{ onClick: () => void }>[] }>;

  const markup = renderToStaticMarkup(notice);
  assert.match(markup, /role="alert"/);
  assert.match(markup, /could not load/);
  assert.match(markup, /<button type="button">Reload<\/button>/);
  assert.doesNotMatch(markup, /Settings/);

  // Reloading is the listener's choice, never automatic.
  assert.equal(reloads, 0);
  notice.props.children[1].props.onClick();
  assert.equal(reloads, 1);
});
