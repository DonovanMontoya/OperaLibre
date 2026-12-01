import assert from "node:assert/strict";
import test from "node:test";
import { check, fc, SEED } from "./propertyCheck.ts";
import {
  androidVersionCode, bumpBuild, readFields, setApp, versionProblems, writeFields
} from "../../../script/version.mjs";
import { compareStableTags, releasePlan } from "../../../script/resolve_release.mjs";
import { changelogBase, previousReleaseTag } from "../../../script/previous_release.mjs";
import { androidReleaseName } from "../../../script/stage_android_release.mjs";
import {
  keyId, privateKeyFromSeed, publicKeyBase64, signEnvelope, verifyManifestEnvelope
} from "../../../script/release_signing.mjs";

type Version = [number, number, number];

const text = (version: Version) => version.join(".");
const order = (left: number[], right: number[]) =>
  left.map((part, index) => part - right[index]).find((difference) => difference !== 0) ?? 0;
const part = fc.integer({ min: 0, max: 30 });
const version = fc.tuple(part, part, part) as fc.Arbitrary<Version>;

// 4ac85621, 4b01248f: a later app version or build never gets a lower or equal
// Android version code, whatever the script lets through.
test("Android version codes rise with the app version and build", () => {
  const wide = fc.tuple(fc.integer({ min: 0, max: 3 }), fc.integer({ min: 0, max: 130 }),
    fc.integer({ min: 0, max: 130 }), fc.integer({ min: -1, max: 130 }));
  check(fc.property(wide, wide, (left, right) => {
    const codes = [left, right].map(([major, minor, patch, build]) => {
      try {
        return androidVersionCode(`${major}.${minor}.${patch}`, build);
      } catch {
        return null;
      }
    });
    if (codes[0] === null || codes[1] === null) return;
    assert.equal(Math.sign(codes[0] - codes[1]), Math.sign(order(left, right)));
  }), 2000);
});

// 4ac85621: whatever is asked of `set app` and `build`, an accepted change
// leaves the app line consistent and moves the store version and code up.
test("accepted app version changes only ever move upward", () => {
  const request = fc.oneof(
    // A null version asks for the current one again.
    fc.record({ set: fc.option(version.map(text), { nil: null, freq: 3 }) }),
    fc.record({ build: fc.option(fc.integer({ min: -2, max: 110 }), { nil: undefined }) })
  );
  check(fc.property(version, fc.integer({ min: 1, max: 99 }), fc.array(request, { maxLength: 12 }),
    (start, build, requests) => {
      let fields: Record<string, string | number> = {
        server: "0.5.6", serverLock: "0.5.6", launcher: "0.5.6", launcherLock: "0.5.6",
        iosVersion: text(start), androidName: text(start), iosBuild: String(build),
        androidCode: String(androidVersionCode(text(start), build))
      };
      for (const asked of requests) {
        let changes;
        try {
          changes = "set" in asked ? setApp(fields, asked.set ?? String(fields.iosVersion)) : bumpBuild(fields, asked.build);
        } catch {
          continue;
        }
        const next = { ...fields, ...changes };
        assert.deepEqual(versionProblems(next), []);
        assert.ok(Number(next.androidCode) > Number(fields.androidCode),
          `${fields.iosVersion} (${fields.iosBuild}) to ${next.iosVersion} (${next.iosBuild})`);
        const position = (state: typeof fields) =>
          [...String(state.iosVersion).split(".").map(Number), Number(state.iosBuild)];
        assert.ok(order(position(next), position(fields)) > 0);
        fields = next;
      }
    }));
});

// 4ac85621: a lockfile checked out with CRLF line endings is read and written
// like one with LF, and a write changes nothing but the version.
test("versions are found and rewritten whichever line endings the files use", () => {
  check(fc.property(version.map(text), version.map(text), fc.constantFrom("\n", "\r\n"),
    (before, after, newline) => {
      const lock = (name: string) => [
        "[[package]]", 'name = "serde"', 'version = "1.0.0"', "",
        "[[package]]", `name = "${name}"`, `version = "${before}"`, 'dependencies = ["serde"]', ""
      ].join(newline);
      const manifest = ["[package]", 'name = "x"', `version = "${before}"`, ""].join(newline);
      const texts = {
        server: manifest, launcher: manifest,
        serverLock: lock("operalibre-server"), launcherLock: lock("operalibre-launcher"),
        android: `versionCode 1030201${newline}versionName "1.3.2"${newline}`,
        ios: `MARKETING_VERSION = 1.3.2;${newline}CURRENT_PROJECT_VERSION = 1;${newline}`
      };
      const names = ["server", "serverLock", "launcher", "launcherLock"];
      const written = writeFields(texts, Object.fromEntries(names.map((name) => [name, after])));
      const fields = readFields(written);
      for (const name of names) assert.equal(fields[name], after);
      for (const [file, content] of Object.entries(written)) {
        assert.equal(content.replaceAll(after, before), texts[file as keyof typeof texts].replaceAll(after, before));
      }
    }));
});

const spelled = fc.tuple(version, fc.boolean()).map(([value, prefixed]) => `${prefixed ? "v" : ""}${text(value)}`);
const numbers = (tag: string) => tag.replace(/^v/, "").split(".").map(Number);

// cd800ff8, b6b9f072: a release is ordered by its numbers; a leading "v" and
// the digit count of a part (0.4.10 after 0.4.9) never change the order.
test("release tags are ordered by their numbers, with or without a v prefix", () => {
  check(fc.property(spelled, spelled, (left, right) => {
    assert.equal(Math.sign(compareStableTags(left, right)), Math.sign(order(numbers(left), numbers(right))));
  }));
  check(fc.property(fc.array(spelled, { maxLength: 12 }), spelled, (tags, tag) => {
    const previous = previousReleaseTag(tags, { channel: "stable", tag });
    const earlier = tags.filter((candidate) => order(numbers(candidate), numbers(tag)) < 0);
    if (earlier.length === 0) return assert.equal(previous, "");
    assert.ok(earlier.includes(previous), `${previous} is not an earlier release`);
    for (const candidate of earlier) assert.ok(order(numbers(candidate), numbers(previous)) <= 0);
  }));
});

// 75260521, ce081af1: release notes start at the previous release only while
// HEAD still descends from it; after a history rewrite they start at a commit
// of HEAD carrying the released tree, and never at an unrelated one.
test("a changelog starts from a point in the current history", () => {
  const history = fc.uniqueArray(fc.tuple(fc.integer({ min: 0, max: 40 }), fc.integer({ min: 0, max: 5 })),
    { selector: ([commit]) => commit, maxLength: 12 });
  check(fc.property(history, fc.integer({ min: 0, max: 45 }), fc.integer({ min: 0, max: 6 }),
    (commits, tagCommit, tagTree) => {
      const listed = commits.find(([commit]) => commit === tagCommit);
      const tree = listed ? listed[1] : tagTree;
      const git = ([command, argument]: string[]) => {
        if (command === "log") return commits.map(([commit, content]) => `c${commit} t${content}`).join("\n");
        return argument.endsWith("^{commit}") ? `c${tagCommit}` : `t${tree}`;
      };
      const carrying = commits.filter(([, content]) => content === tree).map(([commit]) => `c${commit}`);
      let base;
      try {
        base = changelogBase("0.5.6", git);
      } catch {
        return assert.deepEqual(carrying, []);
      }
      assert.equal(base, listed ? "0.5.6" : carrying[0]);
    }));
});

// f5eb7160: the next release follows the highest stable release however the
// list is ordered, and rebuilding an older release never moves the nightly
// feed back to its code.
test("a stable release follows the highest release and only it moves the nightly feed", () => {
  const release = fc.record({ tag: version.map(text), draft: fc.boolean(), prerelease: fc.boolean() });
  check(fc.property(fc.array(release, { maxLength: 8 }), fc.option(version, { nil: undefined }),
    (listed, requested) => {
      const releases = listed.map(({ tag, draft, prerelease }) =>
        ({ tag_name: tag, draft, prerelease, published_at: "2026-01-01T00:00:00Z", assets: [] }));
      const stable = listed.filter((entry) => !entry.draft && !entry.prerelease).map((entry) => numbers(entry.tag));
      const highest = stable.reduce<number[] | null>(
        (best, candidate) => (best && order(best, candidate) >= 0 ? best : candidate), null);
      const plan = releasePlan(
        { event: "workflow_dispatch", channel: "stable", branch: "refs/heads/main", sha: "a".repeat(40),
          tag: requested ? text(requested) : "" },
        (route: string) => (route === "releases/latest" ? { tag_name: "0.0.1" } : { sha: "b".repeat(40) }),
        (route: string) => (route === "releases" ? releases : [])
      );
      if (!requested) {
        assert.equal(plan.tag, highest ? text([highest[0], highest[1], highest[2] + 1]) : "0.1.0");
      }
      assert.equal(plan.nightly_needed, !highest || order(numbers(plan.tag), highest) >= 0);
    }));
});

// 5398e9d5, 66e9b525: a staged Android build is named for the version and
// build inside the APK, and only when the source it was built from agrees.
test("an Android release is named only for the version its source declares", () => {
  const app = fc.tuple(version, fc.integer({ min: 1, max: 99 }));
  const source = fc.oneof(app, fc.record({ build: fc.integer({ min: 1, max: 99 }) }));
  check(fc.property(app, source, ([apkVersion, apkBuild], other) => {
    const [sourceVersion, sourceBuild] = "build" in other ? [apkVersion, other.build] : other;
    const code = (value: Version, build: number) => androidVersionCode(text(value), build);
    const badging = `package: name='com.operalibre.mobile' versionCode='${code(apkVersion, apkBuild)}' versionName='${text(apkVersion)}'\nsdkVersion:'24'`;
    const gradle = `versionCode ${code(sourceVersion, sourceBuild)}\n        versionName "${text(sourceVersion)}"`;
    const same = order([...apkVersion, apkBuild], [...sourceVersion, sourceBuild]) === 0;
    if (!same) return assert.throws(() => androidReleaseName(badging, gradle));
    assert.equal(androidReleaseName(badging, gradle),
      `operalibre-app-${text(apkVersion)}-build.${apkBuild}-android-unsigned.apk`);
  }));
  check(fc.property(app, ([value, build]) => {
    const own = `versionCode ${androidVersionCode(text(value), build)}\nversionName "${text(value)}"`;
    const badging = `package: name='com.operalibre.mobile' versionCode='${androidVersionCode(text(value), build)}' versionName='${text(value)}'`;
    assert.match(androidReleaseName(badging, own), new RegExp(`-${text(value).replaceAll(".", "\\.")}-build\\.${build}-`));
  }));
});

// 352b46b4: a rotation to a root the updaters refuse (a threshold outside one
// to its key count, or a key under another key's id) changes nothing: a
// manifest is trusted exactly as it would be without that rotation.
test("a root rotation the updaters would refuse never changes what is trusted", async () => {
  const keys = [1, 2, 3, 4].map((fill) => privateKeyFromSeed(Buffer.alloc(32, fill).toString("base64")));
  const publicKeys = keys.map(publicKeyBase64);
  const fault = fc.oneof(
    fc.record({ threshold: fc.integer({ min: -2, max: 0 }) }),
    fc.record({ extra: fc.integer({ min: 1, max: 3 }) }),
    fc.record({ swapped: fc.constant(true) })
  );
  const signers = fc.subarray([0, 1, 2, 3]);
  await fc.assert(fc.asyncProperty(fault, fc.subarray([1, 2, 3], { minLength: 2 }), signers,
    async (broken, introduced, signing) => {
      const entries = introduced.map((index) => ({ keyid: keyId(publicKeys[index]), publicKey: publicKeys[index] }));
      if ("swapped" in broken) [entries[0].keyid, entries[1].keyid] = [entries[1].keyid, entries[0].keyid];
      const threshold = "threshold" in broken ? broken.threshold
        : "extra" in broken ? entries.length + broken.extra : 1;
      const rotation = JSON.stringify({ type: "root", version: 2, threshold, keys: entries });
      const payload = JSON.stringify({ type: "manifest", schema: 1 });
      const envelope = {
        payload,
        signatures: signing.map((index) => signEnvelope(keys[index], "manifest", payload)),
        roots: [{ payload: rotation, signatures: [0, ...introduced].map((index) => signEnvelope(keys[index], "root", rotation)) }]
      };
      const outcome = (candidate: object) =>
        verifyManifestEnvelope(candidate, [publicKeys[0]]).then(() => true, () => false);
      assert.equal(await outcome(envelope), await outcome({ ...envelope, roots: [] }));
      assert.equal(await outcome(envelope), signing.includes(0));
    }), { seed: SEED, numRuns: 150 });
});
