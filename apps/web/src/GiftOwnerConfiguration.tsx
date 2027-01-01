import { useEffect, useRef, useState, type FormEvent, type ReactNode } from "react";
import { Check, CircleDashed, TriangleAlert } from "lucide-react";
import { abandonConfiguredGiftSenders, captureGiftOwnerSetupGuard, checkGiftConnection, cleanupConfiguredGiftBroker, deleteGiftOwnerConfiguration, getGiftOwnerConfiguration, installGiftBrokerOnCloudflare, recoverConfiguredGiftSenders, saveGiftOwnerConfiguration } from "./api";
import { giftConnectivityEdit, giftOwnerConfigurationRequest, hasGiftRelay, parseGiftOwnerConfiguration, type GiftConnectionCheck, type GiftOwnerConfiguration as Configuration, type GiftCloudflareSetup, type GiftOwnerConfigurationRequest } from "./giftOwnerSetupModel";
import "./giftOwnerSetup.css";

export type GiftOwnerSetupApi = { captureGuard?: () => () => boolean; load(signal: AbortSignal): Promise<Configuration>; install?(input: GiftCloudflareSetup, signal: AbortSignal): Promise<Configuration>; save(input: GiftOwnerConfigurationRequest, signal: AbortSignal): Promise<Configuration>; remove(signal: AbortSignal): Promise<void>; cleanup(signal: AbortSignal): Promise<{ completed: number; pending: number }>; recover?(signal: AbortSignal): Promise<{ recovered: number; alreadyActive: number; pending: number }>; abandon?(signal: AbortSignal): Promise<{ abandoned: number; completed: number; pending: number }>; check?(signal: AbortSignal): Promise<GiftConnectionCheck> };
const setupApi: GiftOwnerSetupApi = { captureGuard: captureGiftOwnerSetupGuard, load: getGiftOwnerConfiguration, install: installGiftBrokerOnCloudflare, save: saveGiftOwnerConfiguration, remove: deleteGiftOwnerConfiguration, cleanup: cleanupConfiguredGiftBroker, recover: recoverConfiguredGiftSenders, abandon: abandonConfiguredGiftSenders, check: checkGiftConnection };
type Action = "load" | "save" | "install" | "delete" | "cleanup" | "recover" | "abandon" | "check";
// Opens Cloudflare's token form with only the one permission the broker needs.
const CLOUDFLARE_TOKENS = "https://dash.cloudflare.com/profile/api-tokens";
const ACCOUNT_ID_HELP = "Copy the 32-character ID after dash.cloudflare.com/ when you open your account. Some tokens need this even if you have only one account.";
const CLOUDFLARE_RELAY_PRICING = "https://developers.cloudflare.com/realtime/sfu/platform/pricing/";
const CLOUDFLARE_TOKEN_LINK = `${CLOUDFLARE_TOKENS}?permissionGroupKeys=${encodeURIComponent('[{"key":"workers_scripts","type":"edit"}]')}&accountId=${encodeURIComponent("*")}&zoneId=all&name=${encodeURIComponent("OperaLibre book gifts")}`;

function connectionSummary(connectivity: Configuration["connectivity"]) {
  const urls = connectivity.iceServers.flatMap(server => server.urls);
  if (connectivity.cloudflareTurnConfigured) return "Cloudflare TURN is enabled for gifts that need a relay.";
  if (!urls.length) return "Direct connections only, with no STUN or TURN server.";
  return `${urls.join(", ")}. ${connectivity.requireRelay ? "Every gift goes through the TURN relay." : hasGiftRelay(connectivity) ? "The TURN relay is used when a direct connection fails." : "Direct connections only."}`;
}

type RowState = "done" | "problem" | "unchecked";
const ROW_ICONS = { done: Check, problem: TriangleAlert, unchecked: CircleDashed };
type Result = { ok: boolean; text: string } | null;

/** One part of the setup: what is saved here, then what the last check found. */
function StatusRow({ state, title, saved, result }: { state: RowState; title: string; saved: ReactNode; result?: Result }) {
  const Icon = ROW_ICONS[state];
  return <li data-state={state}>
    <Icon size={18} aria-hidden="true" />
    <div>
      <h5>{title}</h5>
      <p>{saved}</p>
      {result ? <p className="gift-owner-configuration__result" data-ok={result.ok || undefined}>{result.text}</p> : null}
    </div>
  </li>;
}

const BROKER_RESULT: Record<GiftConnectionCheck["broker"], string> = {
  ready: "Answered and accepted the saved secret.",
  secretRejected: "The broker rejected the saved secret. Check the broker address and owner secret under Update setup.",
  unexpected: "The broker returned an error. If it’s an older Worker, update it under Update setup.",
  unreachable: "Did not answer. Check this server's internet connection, and that the Worker still exists in your Cloudflare account.",
};

function relayResult(check: GiftConnectionCheck, cloudflare: boolean): Result {
  switch (check.relay) {
    case "working": return { ok: true, text: "This server reached the relay. New links can use it on cellular or another Wi-Fi network." };
    case "refused": return { ok: false, text: cloudflare ? "Cloudflare no longer accepts this key; it may have been deleted under Realtime > TURN Server. To make a new one, open Update setup, then Connection servers, choose Replace the connection servers, enter stun:stun.cloudflare.com:3478 as the STUN server and save. The relay setup then appears again." : "The relay could not be prepared." };
    case "noAnswer": return { ok: false, text: cloudflare ? "Did not answer this server, or Cloudflare could not be reached. Try again in a minute. If it keeps failing, a firewall here may block outgoing UDP to port 3478." : "Did not answer this server. A firewall here may block outgoing UDP to its port." };
    case "notChecked": return { ok: false, text: "Could not be tried from this server." };
    case "notConfigured": return null;
  }
}

/** One sentence on what the last check means for a gift sent now. */
function verdict(check: GiftConnectionCheck, relay: boolean) {
  if (check.broker !== "ready") return "Gifts cannot be sent until the broker answers.";
  if (relay && check.relay === "working") return "The broker and relay both answered.";
  if (relay) return "The relay didn’t connect. Downloads on other networks may fail.";
  return "Downloads on other networks may fail without a relay.";
}

function brokerResult(check: GiftConnectionCheck): Result {
  const limit = check.brokerMaxGiftSeconds;
  if (check.broker !== "ready" || limit === undefined) return { ok: check.broker === "ready", text: BROKER_RESULT[check.broker] };
  if (limit === null) return { ok: false, text: "The broker answered without a link duration. Older brokers may reject links over 15 minutes. Update the broker if longer links fail." };
  return { ok: true, text: `The broker accepts links for up to ${limit === 86400 ? "24 hours" : `${Math.floor(limit / 60)} minutes`}.` };
}

/** Where setup stands: what is saved on this server and, once the owner runs
 * a check, whether the broker and relay actually answer. The check leads,
 * because "will a gift arrive?" is the question this panel answers. */
function SetupStatus({ configuration, check, checking, onCheck }: { configuration: Configuration; check: GiftConnectionCheck | null; checking: boolean; onCheck?: () => void }) {
  const relay = hasGiftRelay(configuration.connectivity);
  const cloudflare = configuration.connectivity.cloudflareTurnConfigured === true;
  const brokerState: RowState = !configuration.configured || (check && check.broker !== "ready")
    ? "problem" : !check || check.brokerMaxGiftSeconds === null ? "unchecked" : "done";
  const relayState: RowState = !configuration.configured ? "unchecked" : !relay ? "problem" : !check ? "unchecked" : check.relay === "working" ? "done" : "problem";
  const heading = !configuration.configured ? "Gifts are not set up yet."
    : check ? verdict(check, relay)
    : relay ? "Saved, not checked yet." : "Downloads on other networks may fail without a relay.";
  const time = check ? new Date(check.checkedAt * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" }) : null;
  return <section className="gift-owner-configuration__status" aria-label="Gift setup status">
    <header>
      <div>
        <p className="gift-owner-configuration__verdict" aria-live="polite">{heading}</p>
        <p>{!configuration.configured ? "Install the broker below to start."
          : time ? `Checked at ${time}.`
          : !relay ? "Set up the relay below for phones on other networks."
          : onCheck ? "A check asks the broker and relay to answer, the way a gift would. It takes up to ten seconds and sends no gift." : ""}</p>
      </div>
      {configuration.configured && onCheck ? <button type="button" disabled={checking} onClick={onCheck}>{checking ? "Checking…" : check ? "Check again" : "Check connection"}</button> : null}
    </header>
    <ul>
      <StatusRow state={brokerState} title="Broker"
        saved={configuration.configured ? <>Installed at {configuration.brokerOrigin?.replace(/^https:\/\//, "")}. {configuration.ownerSecretConfigured ? "Its secret is saved here." : "Its secret is not saved yet: choose Update setup and enter it."}</>
          : "Not installed. Gifts cannot be created until it is."}
        result={check ? brokerResult(check) : null} />
      <StatusRow state={relayState} title="Relay"
        saved={relay ? (cloudflare ? "A Cloudflare relay key is saved here. It carries the book when a phone cannot connect straight to this server." : "Your own TURN relay and its secret are saved here.")
          : configuration.configured ? "The cover can load even if the book can’t download. Set up a relay for phones on cellular or another Wi-Fi network."
          : "Comes after the broker."}
        result={check ? relayResult(check, cloudflare) : null} />
      {check && check.publicAddress !== "notConfigured" ? <StatusRow state={check.publicAddress === "working" ? "done" : "problem"} title="Direct connection"
        saved={check.publicAddress === "working" ? "A STUN server found this server's public address, so some phones elsewhere can connect without the relay." : "The STUN server did not answer, so phones elsewhere need the relay."} /> : null}
      {configuration.configured ? <StatusRow state="done" title="Who can send"
        saved={<>{configuration.allowReaders ? "You and your readers." : "Only you."} Open a book and choose <b>More</b>, then <b>Gift this book</b>.</>} /> : null}
    </ul>
  </section>;
}

/** Broker and connection settings for book gifts. Secrets go to the server
 * only over HTTPS, are never returned, and are cleared from the form on submit. */
export function GiftOwnerConfiguration({ secure, api = setupApi, onChanged }: { secure: boolean; api?: GiftOwnerSetupApi; onChanged?: () => void }) {
  const [configuration, setConfiguration] = useState<Configuration | null>(null);
  const [broker, setBroker] = useState("");
  const [allowReaders, setAllowReaders] = useState(false);
  const [retainSenderState, setRetainSenderState] = useState(false);
  const [autoRecoverSenders, setAutoRecoverSenders] = useState(false);
  const [confirmed, setConfirmed] = useState(false);
  const [deleteConfirmed, setDeleteConfirmed] = useState(false);
  const [abandonConfirmed, setAbandonConfirmed] = useState(false);
  const [busy, setBusy] = useState(false);
  const [running, setRunning] = useState<Action | null>(null);
  const [message, setMessage] = useState("");
  const [changeIce, setChangeIce] = useState(false);
  const [check, setCheck] = useState<GiftConnectionCheck | null>(null);
  // A finished setup shows its status, not its forms, until the owner asks to change it.
  const [editing, setEditing] = useState(false);
  const [stunUrl, setStunUrl] = useState("");
  const [turnUrl, setTurnUrl] = useState("");
  const [relayAllowed, setRelayAllowed] = useState(false);
  const [requireRelay, setRequireRelay] = useState(false);
  const secret = useRef<HTMLInputElement>(null);
  const turnSecret = useRef<HTMLInputElement>(null);
  const cloudflareToken = useRef<HTMLInputElement>(null);
  const [cloudflareAccount, setCloudflareAccount] = useState("");
  const pending = useRef(new Set<AbortController>());
  const operating = useRef(false);
  const sameServer = useRef<(() => boolean) | null>(null);
  useEffect(() => { const requests = pending.current; return () => { for (const controller of requests) controller.abort(); requests.clear(); }; }, []);

  function apply(value: Configuration) {
    const redacted = parseGiftOwnerConfiguration(value);
    setConfiguration(redacted); setBroker(redacted.brokerOrigin ?? ""); setAllowReaders(redacted.allowReaders); setConfirmed(false); setDeleteConfirmed(false);
    setRetainSenderState(redacted.retainSenderState === true);
    setAutoRecoverSenders(redacted.autoRecoverSenders === true);
    setAbandonConfirmed(false);
    setCheck(null);
    setChangeIce(false); setStunUrl(""); setTurnUrl(""); setRelayAllowed(false); setRequireRelay(false);
    if (turnSecret.current) turnSecret.current.value = "";
  }
  async function run(kind: Action, input?: GiftOwnerConfigurationRequest, cloudflare?: GiftCloudflareSetup) {
    if (!secure || operating.current) return;
    if (kind === "load") sameServer.current = api.captureGuard?.() ?? (() => true);
    else if (!sameServer.current?.()) { setConfiguration(null); setMessage("The connected server or sign-in changed. Reload these settings before saving."); return; }
    operating.current = true; setBusy(true); setRunning(kind); setMessage("");
    const controller = new AbortController(); pending.current.add(controller);
    try {
      if (kind === "load") { const response = await api.load(controller.signal); if (!controller.signal.aborted) { if (!sameServer.current?.()) { setConfiguration(null); throw new Error("setup context changed"); } apply(response); } }
      else if (kind === "save") { const response = await api.save(input!, controller.signal); if (!controller.signal.aborted) { apply(response); setMessage("Saved. Gifts can be sent from a book's page."); onChanged?.(); } }
      else if (kind === "install") {
        if (!api.install || !cloudflare) throw new Error("Cloudflare setup is unavailable.");
        const response = await api.install(cloudflare, controller.signal);
        if (!controller.signal.aborted) {
          apply(response);
          if (hasGiftRelay(response.connectivity)) setCloudflareAccount("");
          if (cloudflare.updateOnly) {
            setMessage("Broker updated. Your keys and existing links are unchanged. If gift slots are full, choose Retry broker cleanup under Maintenance.");
          } else if (cloudflare.relayOnly) {
            setMessage("The relay is on. Choose Check connection to test it. Create a new link to use the relay. Earlier links keep their old settings.");
          } else {
            setMessage(hasGiftRelay(response.connectivity)
              ? "Broker reinstalled. Your relay is still set up. Choose Check connection to test both."
              : "Your broker is installed. Next, set up the relay below so gifts can reach phones on other networks.");
          }
          onChanged?.();
        }
      }
      else if (kind === "delete") { await api.remove(controller.signal); if (!controller.signal.aborted) { apply({ configured: false, brokerOrigin: null, ownerSecretConfigured: false, allowReaders: false, productionEnabled: false, connectivity: { iceServers: [], relayAllowed: false, requireRelay: false } }); setMessage("Setup removed from this server. Server backups may still contain the secrets, and your broker keeps running until you delete it."); onChanged?.(); } }
      else if (kind === "recover") { if (!api.recover) throw new Error("Unavailable sender recovery"); const result = await api.recover(controller.signal); if (!controller.signal.aborted) setMessage(`Kept gifts: ${result.recovered} started; ${result.alreadyActive} already active; ${result.pending} pending.`); }
      else if (kind === "abandon") { if (!api.abandon || !abandonConfirmed) throw new Error("Confirmation required"); const result = await api.abandon(controller.signal); if (!controller.signal.aborted) { setAbandonConfirmed(false); setMessage(`Kept gifts cancelled: ${result.abandoned}. Broker cleanup completed: ${result.completed}; pending: ${result.pending}. Copies a recipient already accepted cannot be recalled.`); } }
      else if (kind === "check") { if (!api.check) throw new Error("Unavailable connection check"); const result = await api.check(controller.signal); if (!controller.signal.aborted) setCheck(result); }
      else { const result = await api.cleanup(controller.signal); if (!controller.signal.aborted) setMessage(`Broker cleanup completed: ${result.completed}; still pending: ${result.pending}.`); }
    } catch (failure) {
      if (!controller.signal.aborted) setMessage(kind === "load"
        ? "Gift settings could not be loaded."
        : kind === "install" ? (failure instanceof Error && failure.message ? failure.message : "Cloudflare setup could not be confirmed. Reload before trying again.")
        : kind === "check" ? (failure instanceof Error && failure.message ? `The connection check could not run: ${failure.message}` : "The connection check could not run.")
        : "That could not be confirmed. Saving secrets needs the server in proxy deployment mode behind an HTTPS reverse proxy on the same machine. Gifts that are still waiting can also block a change: cancel them or retry cleanup first. A request that timed out may still have gone through, so reload before trying again.");
    } finally { pending.current.delete(controller); operating.current = false; if (!controller.signal.aborted) { setBusy(false); setRunning(null); } }
  }
  // Reading the redacted settings sends no secret and contacts no broker.
  const load = useRef(run);
  load.current = run;
  useEffect(() => { if (secure) void load.current("load"); }, [secure]);

  function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const entered = secret.current?.value ?? "";
    const enteredTurnSecret = turnSecret.current?.value ?? "";
    if (secret.current) secret.current.value = "";
    if (turnSecret.current) turnSecret.current.value = "";
    if (!configuration || !secure || operating.current) return;
    try {
      const input = giftOwnerConfigurationRequest({ brokerInput: broker, ownerSecret: entered, allowReaders, ownerConfirmed: confirmed, existing: configuration });
      const connectivity = giftConnectivityEdit({ changeIce, stunUrl, turnUrl, turnRestSecret: enteredTurnSecret, relayAllowed, requireRelay });
      void run("save", { ...input, retainSenderState, autoRecoverSenders, ...(connectivity !== undefined ? { connectivity } : {}) });
    }
    catch (failure) { setMessage(failure instanceof Error ? failure.message : "Check the gift settings."); }
  }

  const updatable = configuration?.configured && /^https:\/\/operalibre-share-broker\.[a-z0-9-]+\.workers\.dev$/.test(configuration.brokerOrigin ?? "");
  const brokerAction = !configuration?.configured ? "Set up gifts" : updatable ? "Update broker" : "Reinstall broker";
  function install(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    const apiToken = (cloudflareToken.current?.value ?? "").trim();
    if (cloudflareToken.current) cloudflareToken.current.value = "";
    if (!configuration || !secure || operating.current) return;
    if (!apiToken) { setMessage("Paste the Cloudflare API token first."); return; }
    const accountId = cloudflareAccount.trim();
    const submitter = (event.nativeEvent as SubmitEvent).submitter;
    const updateOnly = updatable && !(submitter instanceof HTMLButtonElement && submitter.value === "reinstall");
    void run("install", undefined, { apiToken, ...(accountId ? { accountId } : {}), ...(updateOnly ? { updateOnly: true } : {}) });
  }
  const cloudflare = api.install ? <form onSubmit={install} autoComplete="off" noValidate><fieldset disabled={busy}>
    <h4>{configuration?.configured ? "Update or reinstall the broker" : "Install the broker"}</h4>
    <p>{updatable
      ? "Update your Cloudflare Worker to support links up to 24 hours and clean up failed gifts. Your keys, relay and existing links stay in place."
      : configuration?.configured ? "Reinstalling creates new broker keys. Previously sent links stop working."
      : "Gifts need a small broker that introduces your server and the recipient's phone. OperaLibre installs it in your own Cloudflare account. A free account is enough for personal use."}</p>
    <ol className="gift-owner-configuration__steps">
      <li><a href={CLOUDFLARE_TOKEN_LINK} target="_blank" rel="noreferrer">Create a Cloudflare token</a>. The link opens Cloudflare in a new tab. Sign in, or make a free account first.</li>
      <li>The form is already filled in. Scroll to the bottom and choose <strong>Continue to summary</strong>, then <strong>Create Token</strong>.</li>
      <li>Cloudflare shows the token once. Choose <strong>Copy</strong>, come back to this tab, and paste it below.</li>
      <li>Choose <strong>{brokerAction}</strong>.</li>
    </ol>
    <label>Cloudflare API token<input ref={cloudflareToken} type="password" autoComplete="new-password" maxLength={512} /><small>Used once for this action and never stored on your server. You can delete the token in Cloudflare afterwards.</small></label>
    <label>Cloudflare Account ID (optional)<input type="text" autoCapitalize="none" spellCheck={false} value={cloudflareAccount} maxLength={64} onChange={event => setCloudflareAccount(event.currentTarget.value)} /><small>{ACCOUNT_ID_HELP}</small></label>
    <button type="submit" className="gift-owner-configuration__primary">{busy ? "Setting up…" : brokerAction}</button>
    {updatable ? <details><summary>Replace broker keys</summary>
      <p>Reinstall only if you need new keys. Previously sent links stop working. Finish or revoke waiting gifts and retry cleanup first.</p>
      <button type="submit" value="reinstall">Reinstall broker</button>
    </details> : null}
  </fieldset></form> : null;

  if (!secure) return <section className="gift-owner-configuration" aria-label="Book gift setup">
    <p role="status">Open OperaLibre in a browser over HTTPS to set up gifts. The broker secret is never sent over plain HTTP, and the phone apps cannot change these settings.</p>
  </section>;

  const collapsed = configuration?.configured && !editing;
  // With no broker yet, the Cloudflare setup leads and the manual form is the alternative.
  const manual = (form: ReactNode) => configuration?.configured || !cloudflare ? form : <details><summary>Use a broker you deployed yourself</summary>{form}</details>;

  return <section className="gift-owner-configuration" aria-label="Book gift setup">
    {!configuration ? <>
      {busy ? <p role="status">Loading gift settings…</p> : null}
      {!busy ? <button type="button" onClick={() => void run("load")}>Reload gift settings</button> : null}
    </> : <>
      <SetupStatus configuration={configuration} check={check} checking={running === "check"} onCheck={configuration.configured && api.check ? () => void run("check") : undefined} />
      {message ? <p role="status">{message}</p> : null}
      {configuration.configured ? null : cloudflare}
      {configuration.configured && api.install && !hasGiftRelay(configuration.connectivity) ? <form onSubmit={event => {
        event.preventDefault();
        const form = event.currentTarget;
        const data = new FormData(form);
        const apiToken = String(data.get("relayToken") ?? "").trim();
        const accountId = String(data.get("relayAccount") ?? "").trim();
        const tokenInput = form.elements.namedItem("relayToken");
        if (tokenInput instanceof HTMLInputElement) tokenInput.value = "";
        void run("install", undefined, { apiToken, ...(accountId ? { accountId } : {}), relayOnly: true });
      }} autoComplete="off"><fieldset disabled={busy}>
        <h4>Set up the relay</h4>
        <p>Cloudflare carries the encrypted book when a phone can’t connect directly. Cloudflare <a href={CLOUDFLARE_RELAY_PRICING} target="_blank" rel="noreferrer">bills your account</a> for relayed data above its monthly free allowance.</p>
        <ol className="gift-owner-configuration__steps">
          <li>Open <a href={CLOUDFLARE_TOKENS} target="_blank" rel="noreferrer">Cloudflare's API tokens page</a> in a new tab, signed in to the account that holds your broker.</li>
          <li>Choose <strong>Create Token</strong>, then <strong>Create Custom Token</strong>. Name it <em>OperaLibre gift relay</em>.</li>
          <li>Under <strong>Permissions</strong>, search for Realtime. Select <strong>Developer Platform → Realtime → Admin</strong>. Limit the token to the account that runs your broker.</li>
          <li>Choose <strong>Continue to summary</strong>, then <strong>Create Token</strong>. Copy it here and choose <strong>Enable Cloudflare relay</strong>.</li>
        </ol>
        <p className="gift-owner-configuration__quiet">This creates a TURN key named <em>OperaLibre book gifts</em> under Realtime &gt; TURN Server in Cloudflare. Gifts use it, so keep it. The token you pasted is not kept, and you can delete it in Cloudflare afterwards.</p>
        <label>Cloudflare relay setup token<input name="relayToken" type="password" required autoComplete="new-password" maxLength={512} />
          <small>Used once to create the relay key, then forgotten.</small></label>
        <label>Relay account ID (recommended)<input name="relayAccount" autoCapitalize="none" spellCheck={false} maxLength={64} defaultValue={cloudflareAccount} /><small>{ACCOUNT_ID_HELP}</small></label>
        <button type="submit" className="gift-owner-configuration__primary">{busy ? "Enabling…" : "Enable Cloudflare relay"}</button>
      </fieldset></form> : null}
      {collapsed ? <div className="gift-owner-configuration__update">
        <button type="button" onClick={() => setEditing(true)}>Update setup</button>
        <p className="gift-owner-configuration__quiet">Update the broker, change who can send, manage connection servers or free old gift slots.</p>
      </div> : null}
      {collapsed ? null : manual(<form onSubmit={save} autoComplete="off" noValidate><fieldset disabled={busy}>
        <h4>{configuration.configured ? "Broker settings" : "Connect your gift broker"}</h4>
        <label>Broker address<input type="url" inputMode="url" autoCapitalize="none" spellCheck={false} value={broker} maxLength={512} required placeholder="https://operalibre-share-broker.example.workers.dev" onChange={event => { setBroker(event.currentTarget.value); setConfirmed(false); }} /></label>
        <label>Broker owner secret<input ref={secret} type="password" autoComplete="new-password" maxLength={1024} /><small>{configuration.ownerSecretConfigured ? "Saved. Leave blank to keep it." : "The secret you chose when you deployed the broker, 32 characters or more."}</small></label>
        <label className="gift-owner-configuration__check"><input type="checkbox" checked={allowReaders} onChange={event => setAllowReaders(event.currentTarget.checked)} /><span>Let readers send gifts too<small>Readers can gift only books they can already open. Off means only you can send.</small></span></label>

        <details><summary>Connection servers</summary>
          <p>{connectionSummary(configuration.connectivity)}</p>
          <p>A STUN server lets two devices behind home routers find each other. A TURN relay carries the book when they still cannot connect, and may cost money. Custom coturn relays use UDP.</p>
          <label className="gift-owner-configuration__check"><input type="checkbox" checked={changeIce} onChange={event => {
            if (turnSecret.current) turnSecret.current.value = "";
            setChangeIce(event.currentTarget.checked);
            setStunUrl(""); setTurnUrl(""); setRelayAllowed(false); setRequireRelay(false);
          }} /><span>Replace the connection servers<small>Whatever you enter below replaces every saved server.</small></span></label>
          {changeIce ? <fieldset className="gift-owner-configuration__advanced">
            <label>STUN server (optional)<input type="text" inputMode="url" autoCapitalize="none" spellCheck={false} value={stunUrl} maxLength={512} placeholder="stun:stun.cloudflare.com:3478" onChange={event => setStunUrl(event.currentTarget.value)} /></label>
            <label>TURN relay (optional)<input type="text" inputMode="url" autoCapitalize="none" spellCheck={false} value={turnUrl} maxLength={512} placeholder="turn:relay.example:3478?transport=udp" onChange={event => { if (turnSecret.current) turnSecret.current.value = ""; setTurnUrl(event.currentTarget.value); }} /></label>
            <label>TURN shared secret<input ref={turnSecret} type="password" autoComplete="new-password" maxLength={512} /><small>The coturn <code>static-auth-secret</code>, 32 characters or more. Enter it again whenever you save a TURN relay.</small></label>
            <label className="gift-owner-configuration__check"><input type="checkbox" checked={relayAllowed} onChange={event => setRelayAllowed(event.currentTarget.checked)} /><span>Allow the TURN relay</span></label>
            <label className="gift-owner-configuration__check"><input type="checkbox" checked={requireRelay} onChange={event => setRequireRelay(event.currentTarget.checked)} /><span>Always use the relay<small>Hides this server's address from recipients.</small></span></label>
          </fieldset> : null}
        </details>

        <details><summary>Server restarts</summary>
          <p>A gift link normally stops working if the server restarts before it is opened.</p>
          <label className="gift-owner-configuration__check"><input type="checkbox" checked={retainSenderState} onChange={event => { setRetainSenderState(event.currentTarget.checked); if (!event.currentTarget.checked) setAutoRecoverSenders(false); }} /><span>Keep waiting gifts across restarts<small>Stores each waiting gift and its keys in the server's data folder until it is received or expires.</small></span></label>
          <label className="gift-owner-configuration__check"><input type="checkbox" disabled={!retainSenderState} checked={autoRecoverSenders} onChange={event => setAutoRecoverSenders(event.currentTarget.checked)} /><span>Resume them automatically at startup</span></label>
        </details>

        <label className="gift-owner-configuration__check"><input type="checkbox" checked={confirmed} onChange={event => setConfirmed(event.currentTarget.checked)} /><span>I run this broker and accept its costs.</span></label>
        <button type="submit" className="gift-owner-configuration__primary" disabled={!confirmed}>{busy ? "Saving…" : "Save gift setup"}</button>
        <p className="gift-owner-configuration__quiet">Secrets are stored in this server's database and its backups, and are never shown again.</p>
      </fieldset></form>)}
      {configuration.configured && editing && cloudflare ? <details><summary>Update or reinstall the broker</summary>{cloudflare}</details> : null}
      {configuration.configured && editing ? <details><summary>Maintenance</summary><div className="gift-owner-configuration__actions">
        <div><button type="button" disabled={busy || !configuration.retainSenderState || !api.recover} onClick={() => void run("recover")}>Resume kept gifts</button>
          <p>Restarts gifts that were kept across a server restart. Their links stay the same.</p></div>
        <div><button type="button" disabled={busy} onClick={() => void run("cleanup")}>Retry broker cleanup</button>
          <p>Frees slots held by expired, failed or revoked gifts once the broker confirms cleanup.</p></div>
        <div><label className="gift-owner-configuration__check"><input type="checkbox" checked={abandonConfirmed} disabled={busy} onChange={event => setAbandonConfirmed(event.currentTarget.checked)} /><span>Cancel every kept gift, including readers' gifts</span></label>
          <button type="button" disabled={busy || !abandonConfirmed || !api.abandon} onClick={() => void run("abandon")}>Cancel kept gifts</button></div>
        <div><label className="gift-owner-configuration__check"><input type="checkbox" checked={deleteConfirmed} disabled={busy} onChange={event => setDeleteConfirmed(event.currentTarget.checked)} /><span>Remove the broker from this server<small>Backups keep the old secrets, and gifts already sent are not revoked.</small></span></label>
          <button type="button" disabled={busy || !deleteConfirmed} onClick={() => void run("delete")}>Remove gift setup</button></div>
      </div></details> : null}
    </>}
    {!configuration && message ? <p role="status">{message}</p> : null}
  </section>;
}
