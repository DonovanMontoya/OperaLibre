---
title: Book Gifts
nav_order: 9
---

# Book gifts (experimental)

A book gift sends one book from your server to one person as a private link. They open the link in the OperaLibre app on their phone, unwrap it, read your note, and accept. The book is then saved on their phone and works with no account and no server of their own.

The book travels over an encrypted connection from your server to their phone. With a relay enabled, it can also cross networks that block a direct connection. Your server makes only outgoing connections, so it does not need a port forwarded or a public address. Book gifts are off until the owner turns them on.

Book gifts are experimental. They have been tested from a Linux server to the iPhone app in the simulator, over a home network and Tailscale. They have not yet been tested on a physical phone, on Android, or between two separate home networks. Expect rough edges and report what you find.

## What you need

| Piece | What it does | Cost |
| --- | --- | --- |
| An OperaLibre server on Linux or macOS | Sends the book. Windows servers cannot send gifts yet. | |
| HTTPS in front of the server | Needed while you set gifts up. Tailscale Serve, Cloudflare Tunnel, or Caddy all work. | Free options exist |
| A Cloudflare account | Runs the gift broker, which introduces your server and the recipient's phone to each other. OperaLibre installs the broker for you. | Free plan is enough for personal use |
| A STUN server | Tells each side its public address so they can connect directly. | Free (Cloudflare and others run public ones) |
| A TURN relay (optional) | Carries the book when a direct connection is impossible. | You host or pay for it |
| The OperaLibre app on the recipient's phone | Receives and stores the book. A browser cannot receive a gift. | |

### How the pieces fit

1. You choose a book and create a gift. Your server reserves a private room on your broker and stores an encrypted preview there (title, cover thumbnail, your note). The keys to that preview exist only inside the gift link.
2. The recipient opens the link. Their app reads and decrypts the preview from the broker. Nothing else is downloaded yet.
3. When they accept, the app and your server exchange connection details through the broker and open a direct, encrypted WebRTC connection. Each side reaches out from behind its own router, which is why no port forwarding is needed.
4. The book is sent in pieces over that connection, checked against a signed checksum, and saved on the phone.

The broker never receives the book. It sees the encrypted preview, connection details, and the network addresses of the server and the phone. The recipient's phone learns your server's public address, as with any direct connection. To hide it, use a TURN relay and turn on **Always use the relay**.

## 1. Put HTTPS in front of the server

Gift setup handles secrets, so the server accepts it only with `deployment_mode = proxy` in `server.config` and an HTTPS reverse proxy on the same machine. This keeps the secrets from ever crossing the network in plain text. None of these options needs a forwarded port:

- **Tailscale Serve:** `tailscale serve --bg --https=443 http://127.0.0.1:4920` gives the server an HTTPS address inside your tailnet.
- **Cloudflare Tunnel:** `cloudflared` gives it a public HTTPS address through an outgoing tunnel.
- **Caddy or another reverse proxy** on the same machine, if you already have a domain.

See [Deployment](deployment.md) and [Configuration](configuration.md#reference) for the server side of each. If your server already runs this way, there is nothing to change.

Gifts themselves do not travel through this proxy. It is only for you, when you open OperaLibre to manage the server.

## 2. Turn gifts on

1. Open OperaLibre in a browser at its HTTPS address and sign in as the owner. The phone apps cannot change these settings.
2. Go to **Administration → Experiments → Book gifts** and turn it on.

## 3. Set up the broker

The broker is a small Cloudflare Worker that runs in your own Cloudflare account; there is no shared one. OperaLibre installs it for you:

1. Under **Install the broker**, choose **Create a Cloudflare token**. Cloudflare opens in a new tab. Sign in, or make a free account.
2. The page is already filled in with the one permission needed, editing Workers. Scroll to the bottom and choose **Continue to summary**, then **Create Token**.
3. Cloudflare shows the token once. Copy it, go back to OperaLibre, paste it into **Cloudflare API token**, and choose **Set up gifts**.

The status panel at the top of the page says whether gifts should reach phones, with rows for **Broker**, **Relay**, and **Who can send**. **Check connection** asks the broker and relay to answer the way a gift would; it takes up to ten seconds and sends no gift. Once the broker is installed, the settings are tucked away: choose **Update setup** to reach **Connection servers**, **Server restarts**, **Update or reinstall the broker** and **Maintenance**.

Your server contacts Cloudflare once, installs the broker, creates its secrets, and saves a STUN server (`stun:stun.cloudflare.com:3478`). The token is used for that one installation and is not stored; you can delete it in Cloudflare afterwards. A brand new broker can take a minute to start answering.

If the token works for more than one Cloudflare account, open **More than one Cloudflare account?** and enter the Account ID of the one to use.

For links longer than 15 minutes, update the server and recipient app, then reinstall the broker so all three support the longer lifetime. Existing shorter links keep their original expiry.

After a server update that changes gifts, open **Update or reinstall the broker** and paste a token again. This also replaces the broker's secrets, so links you have already sent stop working.

The Workers free plan allows about 100,000 requests a day, far more than personal gifting uses. Check [Cloudflare's current limits](https://developers.cloudflare.com/workers/platform/limits/) before relying on that; when a free limit is reached, gifts fail until the next day.

### Enable gifts across networks

Until this is done, a gift only arrives when the phone is on the same network as your server. A phone on cellular or another Wi-Fi network usually needs a relay. It takes a second Cloudflare token with a different permission:

1. Open [Cloudflare's API tokens page](https://dash.cloudflare.com/profile/api-tokens) and sign in to the account that holds your broker.
2. Choose **Create Token**. At the bottom of the list, beside **Create Custom Token**, choose **Get started**.
3. Give it a name, such as "OperaLibre gift relay".
4. Under **Permissions**, set the three boxes to **Account**, **Cloudflare Realtime** and **Edit**.
5. Under **Account Resources**, choose **Include** and your account.
6. Choose **Continue to summary**, then **Create Token**, and copy the token.
7. In OperaLibre, under **Set up the relay**, paste it into **Cloudflare relay setup token** and choose **Enable Cloudflare relay**.

OperaLibre creates a TURN key in that account and keeps the key on your server. Each new gift gets temporary relay credentials that expire with the link. Links made before the relay was on keep their original settings, so create a new gift afterwards.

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
3. Add a personal message if you like, choose how long the link works (5 minutes, 15 minutes, 1 hour, 6 hours, or 24 hours), and choose **Create gift link**.
4. Copy the link and send it privately. Anyone who has the link can claim the gift, and it can be claimed once.

Keep the server running until the gift arrives. **Revoke gift** in the same sheet cancels a link that has not been used. A copy someone has already accepted cannot be taken back.

The server also revokes a sender's unused gifts and stops any transfer in progress when the sender's account is removed, when a reader loses access to the gifted book, or when an owner is demoted while readers are not allowed to send.

## 5. Receive a gift

1. Install the OperaLibre app on the phone. Gifts need a build that includes them: a recent nightly or TestFlight build.
2. Open the gift link. The page that appears offers **Open in OperaLibre**.
3. The first time, the app says book gifts are turned off on this device and offers **Turn on gifts and open**. To turn receiving off again, use **Settings → Receive book gifts**.
4. Tap the parcel to unwrap it, read the note, and choose **Accept book**. Nothing is downloaded before that.

The book appears on the shelf as a book on this device.

## When the two sides cannot connect

The parcel and note come from the broker. After the recipient taps **Accept book**, the phone connects to the sender's server to download the files. If the phone reports that this connection failed, one of the networks may block the direct connection.

On the sender’s server, open the gift setup and choose **Check connection**. The **Relay** row says whether a relay is saved and whether it answered, for example when a Cloudflare key was deleted or outgoing UDP is blocked. If no relay is set up, [enable gifts across networks](#enable-gifts-across-networks) and create a new gift. The recipient can open it on their existing connection.

Owners who run [coturn](https://github.com/coturn/coturn) can use their own public UDP relay. Under **Connection servers**, enter the TURN URL (for example, `turn:relay.example.com:3478?transport=udp`), the coturn `static-auth-secret` used with `use-auth-secret`, and tick **Allow the TURN relay**. Relayed transfers use that host’s bandwidth.

## Limits

- A gift link works for at most 24 hours and can be claimed once.
- A gift can be up to `max_book_download_gib` in size and never more than 25 GiB, but it must finish before the link expires, so very large audiobooks may not make it on a slow connection.
- Waiting gifts have their own slots, as many as `max_concurrent_book_downloads` allows. With the default of `1`, one gift can wait at a time. A waiting gift does not hold up offline downloads. Raise the setting to let more gifts wait at once.
- Gift links open the app with an `operalibre://` link. Another app on the phone could register the same kind of link, so recipients should cancel if anything other than OperaLibre offers to open it.
- Nothing removes copy protection, and protected files the server recognizes are left out. Only share books you have the right to share.

## Turning it off

Turning off **Administration → Experiments → Book gifts** stops gifts at once: transfers in progress end, and links already sent stop working until it is turned back on. Your broker settings are kept. To remove them from the server, open **Maintenance** and choose **Remove gift setup**. To stop the broker itself, delete the `operalibre-share-broker` Worker under **Workers & Pages** in the Cloudflare dashboard.

The broker secrets are stored in the server's database and therefore in its backups. If a backup is exposed, use **Update or reinstall the broker** to give the broker new secrets.
