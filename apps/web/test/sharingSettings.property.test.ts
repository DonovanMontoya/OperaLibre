import assert from "node:assert/strict";
import test from "node:test";
import { check, fc } from "./propertyCheck.ts";
import { isAnnouncingFinishes, isNotifiedOfFinishes, isSharingProgress, supportsFinishFeed } from "../src/sharingSettings.ts";
import type { AuthUser } from "../src/types.ts";

const flag = fc.option(fc.boolean(), { nil: undefined });
const user = fc.record({ shareProgress: flag, announceFinishes: flag, notifyFinishes: flag }).map(flags => {
  const account = { id: "u", username: "reader", isAdmin: false, isOwner: false } as AuthUser;
  for (const [key, value] of Object.entries(flags)) if (value !== undefined) Object.assign(account, { [key]: value });
  return account;
});

// 58765e6d: a server without the finish feed must not show switches that read as on.
test("finish announcements and notices are on only where the server has the feed and the reader shares progress", () => {
  check(fc.property(user, account => {
    const hasFeed = typeof account.announceFinishes === "boolean" && typeof account.notifyFinishes === "boolean";
    assert.equal(supportsFinishFeed(account), hasFeed);
    for (const [on, stored] of [[isAnnouncingFinishes(account), account.announceFinishes], [isNotifiedOfFinishes(account), account.notifyFinishes]] as const) {
      if (!hasFeed || !isSharingProgress(account)) assert.equal(on, false);
      else assert.equal(on, stored);
    }
    // Progress sharing itself predates the field and stays on unless turned off.
    assert.equal(isSharingProgress(account), account.shareProgress !== false);
  }));
});
