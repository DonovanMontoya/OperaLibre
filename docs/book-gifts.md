---
title: Book Gifts
nav_order: 9
---

# Book gifts (experimental)

A book gift sends one book from your server to one person as a private link. They open the link in the OperaLibre app on their phone, unwrap it, read your note, and accept. The book is then saved on their phone and works with no account and no server of their own.

The book travels over an encrypted connection from your server to their phone. With a relay enabled, it can also cross networks that block a direct connection. Your server makes only outgoing connections, so it does not need a port forwarded or a public address. Book gifts are off until the owner turns them on.

Book gifts are experimental. Tests cover a Linux sender, an iPhone simulator, and transfers through Cloudflare TURN with direct UDP blocked. Physical phone testing is still needed.

## What you need

| Piece | What it does | Cost |
| --- | --- | --- |
| An OperaLibre server on Linux or macOS | Sends the book. Windows servers cannot send gifts yet. | |
| HTTPS in front of the server | Needed while you set gifts up. Tailscale Serve, Cloudflare Tunnel, or Caddy all work. | Free options exist |
| A Cloudflare account | Runs the gift broker, which introduces your server and the recipient's phone to each other. OperaLibre installs the broker for you. | Free plan is enough for personal use |
| A STUN server | Tells each side its public address so they can connect directly. | Free (Cloudflare and others run public ones) |
| A TURN relay (recommended for other networks) | Carries encrypted audio and other book files when a direct connection fails. | You host it or use a provider such as Cloudflare |
| The OperaLibre app on the recipient's phone | Receives and stores the book. A browser cannot receive a gift. | |

### How the pieces fit

1. You choose a book and create a gift. Your server reserves a private room on your broker and stores an encrypted preview there (title, cover thumbnail, your note). The keys to that preview exist only inside the gift link.
2. The recipient opens the link. Their app reads and decrypts the preview from the broker. Nothing else is downloaded yet.
3. When they accept, the app and your server exchange connection details through the broker. They open an encrypted WebRTC connection directly or through the configured relay. Neither side needs port forwarding.
4. The book is sent in pieces over that connection, checked against a signed checksum, and saved on the phone.

The broker never receives the book. It sees the encrypted preview, connection details, and the network addresses of the server and the phone. The recipient's phone learns your server's public address, as with any direct connection. To hide it, use a TURN relay and turn on **Always use the relay**.

## 1. Put HTTPS in front of the server

Gift setup handles secrets, so the server accepts it only with `deployment_mode = proxy` in `server.config` and an HTTPS reverse proxy on the same machine. This keeps the secrets from ever crossing the network in plain text. None of these options needs a forwarded port:

- **Tailscale Serve:** `tailscale serve --bg --https=443 http://127.0.0.1:4920` gives the server an HTTPS address inside your tailnet.
- **Cloudflare Tunnel:** `cloudflared` gives it a public HTTPS address through an outgoing tunnel.
- **Caddy or another reverse proxy** on the same machine, if you already have a domain.

See [Deployment](deployment.md) and [Configuration](configuration.md#reference) for the server side of each. If your server already runs this way, there is nothing to change.

The HTTPS proxy lets you manage the server. You can keep it private to your tailnet. Recipients only need the gift link, the phone app and internet access. They do not need Tailscale or a login on your server.

## 2. Turn gifts on

1. Open OperaLibre in a browser at its HTTPS address and sign in as the owner. The phone apps cannot change these settings.
2. Go to **Administration → Experiments → Book gifts** and turn it on.

## 3. Set up the broker

The broker is a small Cloudflare Worker in your own account. OperaLibre can install it for you.

**Already set up?** After upgrading the server, use **Update setup → Update or reinstall the broker → Update broker** to publish the new HTTPS gift page. A server upgrade leaves deployed Workers unchanged. If you manage a custom Worker, redeploy it from the current release. Recipients also need an app version with **Open a gift**.

1. Under **Install the broker**, choose **Create a Cloudflare token**. Cloudflare opens in a new tab. Sign in, or make a free account.
2. The page is already filled in with the one permission needed, editing Workers. Scroll to the bottom and choose **Continue to summary**, then **Create Token**.
3. Cloudflare shows the token once. Copy it, return to OperaLibre and paste it into **Cloudflare API token**. Enter the **Cloudflare Account ID** if you have several accounts or the token cannot list them. You can copy it from the account dashboard URL immediately after `dash.cloudflare.com/`.
4. Choose **Set up gifts**. For recipients outside your network, [set up the relay](#enable-gifts-across-networks) next.

**Check connection** tests the broker and relay from the server without sending a book. The **Broker** row shows the maximum link duration when the Worker reports one. The **Relay** row tells you whether the server could reach the relay. Only a download tests the recipient’s connection.

Your server contacts Cloudflare once, installs the broker, creates its secrets, and saves a STUN server (`stun:stun.cloudflare.com:3478`). The token is used for that one installation and is not stored; you can delete it in Cloudflare afterwards. A brand new broker can take a minute to start answering.

### Update an older broker

If 15-minute links work and longer links fail, update the server and recipient app. The Worker is a separate deployment. Under **Update setup → Update or reinstall the broker**, enter a token with permission to edit Workers in the same Cloudflare account. Choose **Update broker**. This updates the standard OperaLibre Worker in place and preserves its keys, rooms, relay and existing link expirations. For a custom broker address, deploy the current Worker through your usual deployment process.

Choose **Check connection** again. The current broker supports up to 24 hours. If previous attempts filled the gift slots, choose **Update setup → Maintenance → Retry broker cleanup**. This asks the broker to confirm cleanup of expired, failed or revoked gifts. If an attempt is still pending, retry when the broker is reachable or after the original expiry.

Use **Replace broker keys → Reinstall broker** only when you need new keys. Finish or revoke waiting gifts and run cleanup first. Replacing the keys invalidates earlier links.

Waiting links use Cloudflare requests even before anyone opens them. The server checks less often after the first 20 seconds. One unopened 24-hour link uses up to about 44,000 checks. Several long-lived gifts and other Workers share the account’s [daily request allowance](https://developers.cloudflare.com/workers/platform/limits/). Choose a shorter lifetime when you can and revoke links you no longer need.

### Enable gifts across networks

The cover and note can load even when the book cannot download. The default STUN server helps the two devices try a direct connection. If either network blocks it, the devices need a TURN relay. To add Cloudflare TURN, create a separate setup token.

1. Open [Cloudflare's API tokens page](https://dash.cloudflare.com/profile/api-tokens) and sign in to the account that holds your broker.
2. Choose **Create Token**. At the bottom of the list, beside **Create Custom Token**, choose **Get started**.
3. Give it a name, such as "OperaLibre gift relay".
4. Under **Permissions**, search for Realtime and choose **Developer Platform → Realtime → Admin**.
5. Limit the token to the account that runs your broker.
6. Choose **Continue to summary**, then **Create Token**, and copy the token.
7. In OperaLibre, under **Set up the relay**, paste it into **Cloudflare relay setup token**, enter the **Relay account ID** and choose **Enable Cloudflare relay**.
8. Choose **Check connection**. Once both the broker and relay respond, create a **new** gift link and send it privately.

OperaLibre creates a TURN key named **OperaLibre book gifts**. Keep that key. You can delete the one-time setup token after setup. Each new gift gets temporary relay credentials that expire with the link. Earlier links keep their original connection settings.

The server needs outbound UDP to the relay. An updated recipient app can use either UDP or TLS on port 443. Earlier gift-capable builds can use the sender’s relay when their network allows UDP. Cloudflare bills relayed bandwidth to the owner after its shared monthly free allowance. [Cloudflare Realtime pricing](https://developers.cloudflare.com/realtime/sfu/platform/pricing/)

To turn this off, replace the connection servers under **Connection servers**. You can delete the OperaLibre TURN key in Cloudflare to stop issuing credentials with that key.

Optional settings, once the broker is set up:

- **Let readers send gifts too.** Off by default, so only the owner can send. Readers can only gift books they can already open.
- **Server restarts.** A waiting gift normally stops working if the server restarts before it is opened. **Keep waiting gifts across restarts** stores each waiting gift in the server's data folder until it is received or expires.
- **Connection servers.** Change the STUN server or add a TURN relay. See [When the two sides cannot connect](#when-the-two-sides-cannot-connect).

### Deploying the broker yourself

If you would rather not give your server a Cloudflare token, deploy the broker from the `share-broker` folder of the OperaLibre source. You need Node.js 22 or newer:

```bash
git clone https://github.com/DonovanMontoya/OperaLibre.git
cd OperaLibre/share-broker
npx wrangler login
npx wrangler deploy
```

`wrangler deploy` prints the broker's address, such as `https://operalibre-share-broker.your-name.workers.dev`. Next, create two secrets. The first is the owner secret your server uses to prove it may create gifts. The broker stores only its SHA-256 digest:

```bash
# The owner secret. Save this; you will paste it into OperaLibre.
openssl rand -hex 32

# Its digest. Paste the 64-character result when wrangler asks.
printf '%s' 'PASTE-THE-OWNER-SECRET-HERE' | shasum -a 256
npx wrangler secret put OWNER_SECRET_DIGEST_HEX

# A second random value, used only inside the broker. You never need it again.
openssl rand -hex 32
npx wrangler secret put SIGNING_SECRET
```

On Linux, use `sha256sum` in place of `shasum -a 256`.

Then, in OperaLibre, open **Use a broker you deployed yourself**. Enter the **Broker address** and the **Broker owner secret**. Open **Connection servers**, tick **Replace the connection servers**, and enter a STUN server such as `stun:stun.cloudflare.com:3478`. Tick **I run this broker and accept its costs**, then **Save gift setup**.

Either way, you can check the broker by opening `https://your-broker-address/gift` in a browser. A page titled "Someone sent you a book" saying the link is incomplete means it is running.

## 4. Send a gift

1. Open a book's page and choose **More → Gift this book**.
2. Choose what to include. The audiobook, ebook, and cover are selected by default when available. You can change the selection or add read-along timing if supported. The sheet shows the size.
3. Add a personal message if you like, choose how long the link works (5 minutes, 15 minutes, 1 hour, 6 hours, or 24 hours), confirm you have the right to distribute the selected files, then choose **Create gift link**.
4. If the link uses gift.operalibre.com, you can switch to the sender’s original broker address without creating another gift. Copy the link and send it privately. Anyone who has the link can claim the gift, and it can be claimed once.

Keep the server running until the gift arrives. **Revoke gift** cancels a link. If you have closed the sheet, open **Gift this book** on any book, expand **Your pending gifts** and confirm which link to revoke. Revoking a link stops an unfinished transfer. A copy someone has already accepted cannot be taken back.

The server also revokes a sender's unused gifts and stops any transfer in progress when the sender's account is removed, when a reader loses access to the gifted book, or when an owner is demoted while readers are not allowed to send.

## 5. Receive a gift

1. Install a recent OperaLibre phone app that includes **Open a gift**.
2. Tap the link in your message. If OperaLibre opens the gift, skip to step 4. Otherwise, copy the complete private HTTPS link from the sender’s message or choose **Copy private gift link** on the gift page. Keep it private. Anyone with a copy can claim the book.
3. Tap **Open OperaLibre** on the gift page. If the form doesn’t open, choose **Open a gift** on the sign-in screen or under **Settings → Behavior**. Paste the link, check the service address and choose **Preview gift**.
4. The first time, the app asks you to **Turn on gifts and open**. To turn receiving off again, use **Settings → Behavior → Receive book gifts**.
5. Tap the parcel to unwrap it, read the note, and choose **Accept book** to download the book.

Direct opening requires a verified association between the app and the link’s domain. On supported iPhones and iPads, gift.operalibre.com opens the app using Universal Links. The private part after `#` stays out of the website request. The sender’s broker still handles the invitation. On Android and older builds, use the paste option if the link opens in your browser.

Choose **Done** to return to OperaLibre. The book is available on the device’s shelf. On older builds, if a successful download does not appear right away, close and reopen the app.

## When the two sides cannot connect

The parcel and note come from the broker. After the recipient taps **Accept book**, the phone connects to the sender's server to download the files. If the phone reports that this connection failed, one of the networks may block the direct connection.

On the sender’s server, open the gift setup and choose **Check connection**. The **Relay** row says whether a relay is saved and whether it answered, for example when a Cloudflare key was deleted or outgoing UDP is blocked. If no relay is set up, [enable gifts across networks](#enable-gifts-across-networks) and create a new gift. The recipient can open it on their existing connection.

If creating a link fails, check whether the broker [needs an update](#update-an-older-broker). A full transfer slot means another gift is waiting or transferring. Let it finish or expire, or revoke the waiting link. Cleanup only frees slots for gifts the broker can confirm are no longer active.

If the phone downloaded the book but could not save it, check the available storage and choose **Retry saving**. OperaLibre verifies the downloaded files again and adds them to the library without claiming the link a second time.

Owners who run [coturn](https://github.com/coturn/coturn) can use their own public UDP relay. Under **Connection servers**, enter the TURN URL (for example, `turn:relay.example.com:3478?transport=udp`), the coturn `static-auth-secret` used with `use-auth-secret`, and tick **Allow the TURN relay**. Relayed transfers use that host’s bandwidth.

## Limits

- A gift link works for at most 24 hours and can be claimed once.
- A gift can be up to `max_book_download_gib` in size and never more than 25 GiB, but it must finish before the link expires, so very large audiobooks may not make it on a slow connection.
- Waiting gifts have their own slots, as many as `max_concurrent_book_downloads` allows. With the default of `1`, one gift can wait at a time. A waiting gift does not hold up offline downloads. Raise the setting to let more gifts wait at once.
- Only the original HTTPS gift link works. If a page still offers **Open in OperaLibre**, copy the HTTPS link from the original message instead.
- Nothing removes copy protection, and protected files the server recognizes are left out. Only share books you have the right to share.

## Turning it off

Turning off **Administration → Experiments → Book gifts** stops gifts at once: transfers in progress end, and links already sent stop working until it is turned back on. Your broker settings are kept. To remove them from the server, open **Maintenance** and choose **Remove gift setup**. To stop the broker itself, delete the `operalibre-share-broker` Worker under **Workers & Pages** in the Cloudflare dashboard.

The broker secrets are stored in the server's database and therefore in its backups. If a backup is exposed, use **Update or reinstall the broker** to give the broker new secrets.
