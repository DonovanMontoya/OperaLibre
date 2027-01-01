---
title: Privacy Policy
nav_order: 10
---

# OperaLibre Privacy Policy

**Effective date:** July 18, 2026  
**Last updated:** December 31, 2026

OperaLibre is an audiobook player that can use audio files stored on your device or connect to an OperaLibre server chosen by you. On iPhone and iPad, you can also choose a Jellyfin server. This Privacy Policy explains how the OperaLibre application (the **“App”**) handles information.

## Summary

OperaLibre does not include advertising or tracking technology. The developer does not operate a central OperaLibre cloud service and does not receive your audiobook library, listening activity, account credentials, or server address through the App.

When you connect the App to a server, information is exchanged directly between your device and that server. The person or organization operating the server controls the information stored there and is responsible for its own privacy and security practices.

## Information handled by the App

Depending on the features you use, the App may handle the following information.

### Server and account information

When you sign in to your server, the App handles:

- the server address;
- the username and password you enter during sign-in;
- an authentication or session token returned by the server; and
- basic account information returned by the server, such as a user ID, username, and account privileges.

Your sign-in information is sent directly to the server you select. The App stores the server address and authentication token on your device so that you can remain signed in. The App does not retain your password after the sign-in request is completed.

On iPhone and iPad, the Jellyfin connection also sends an installation-specific device ID, the client name, and playback activity to the Jellyfin server you choose. The App uses the access token issued by that server to stream media and save permitted downloads.

When an administrator adds an Audible account through the optional Libation integration, the Audible password and multi-factor authentication are entered on Amazon's website rather than in OperaLibre. The final browser response URL is sent once to the selected OperaLibre server so its local Libation installation can finish authentication. OperaLibre does not persist that URL; Libation stores the resulting account tokens in the server's private data directory.

### Audiobook and listening information

When you connect a Libro.fm account for server imports, the email and password are sent through your
selected OperaLibre server to Libro.fm. The server retains the resulting token
and cached purchase list in its private data directory, not the password. These
are scoped to your OperaLibre user through the API. Imported audio becomes part
of the server library and follows its access rules. Disconnecting removes the
connection and cached purchase list while keeping imported books. Purchase cover
images may be loaded directly from Libro.fm's image hosts.

When you choose **This device** in the native app, Libro.fm sign-in, catalog
requests, and audio downloads go directly from the device to Libro.fm and its
delivery hosts, without an OperaLibre server. The password is not saved. The token
is stored in iOS Keychain or encrypted with an Android Keystore key in app-private,
non-backed-up storage. Purchase metadata and import status are cached locally;
native background jobs retain temporary signed download URLs. This device
connection is shared by users of the app installation, not scoped to a server
login. Disconnect removes the connection/cache while leaving imported audio and
listening history. Device imports are not automatically uploaded to a server.

The App may receive or create:

- audiobook titles, authors, narrators, descriptions, chapters, cover artwork, and other library metadata;
- audio streams and audiobook files;
- playback position, listening progress, completion status, and related timestamps;
- a reading log recorded by the server: when each listening session started and ended, how long it lasted, which book it covered, the playback speed, the kind of client used, and the time zone offset reported by the device;
- a record of each book finished, including the date and a copy of that book's title, author, narrator, runtime, and catalog identifiers, which the server keeps even after the audiobook itself is removed;
- passages you highlight in an ebook and the notes you write on them;
- playback preferences such as listening speed; and
- downloaded books and cached library information used for offline playback.

When you use a connected server, this information is exchanged directly with that server as necessary to browse your library, stream or download audio, display artwork, and synchronize playback progress and ebook highlights. Some information is also cached on your device to provide the App’s features.

If the server owner installs and enables the optional follow-along sync generator, the selected OperaLibre server processes audiobook audio and EPUB text locally to create sentence timing maps. Audiobook contents are not sent to the developer or to a speech-recognition service, unless the owner chooses OpenAI speech recognition with their own API key. In that case, the server uploads the narration of each book it syncs to OpenAI in short clips, using the owner's own OpenAI API key, and OpenAI handles that audio under its own terms; book text, accounts, listening progress, and history are not sent. Switching back deletes the key and stops further uploads, but does not recall audio already sent. Installing the add-on and its first use download software and model files from their upstream hosts, which may receive ordinary request information such as the server's IP address and request time.

### Files selected from your device

If you choose the on-device library feature, the App lets you select supported audiobook files using the system file picker. Selected files are copied into the App’s private storage, and related library metadata and playback progress are stored locally. The developer does not receive these files or related listening information.

### Local-network access

The App may request permission to access your local network so it can connect to your audiobook server on your home network. This access is used only to communicate with servers you select.

### Technical network information

Whenever your device communicates with a server, that server may receive technical information ordinarily included in network requests, such as your IP address, request time, and device or client information. The server operator determines whether and for how long server logs are retained.

## How information is used

Information handled by the App is used to:

- connect and authenticate with the server you choose;
- display and search your audiobook library;
- stream, download, and play audiobooks;
- save and synchronize listening progress, ebook highlights, and notes;
- provide chapters, artwork, readalong material, and playback controls;
- remember your server and playback preferences; and
- diagnose connection or playback errors shown to you in the App.

The developer does not use information from the App for advertising, cross-app tracking, profiling, or sale to data brokers.

## Storage and retention

### On your device

Server settings, authentication tokens, playback preferences, cached metadata, listening progress, ebook highlights and notes, imported files, and downloaded media may remain on your device until you sign out, remove a download or imported book, clear the relevant App data, or uninstall the App. Some cached information may remain until the App’s storage is cleared or the App is removed.

### On an OperaLibre server

An OperaLibre server may store usernames, password hashes, session tokens, library metadata, audiobook and readalong files, per-user listening progress, per-user ebook highlights and notes, and a per-user reading log. After you remove a highlight, the server keeps its identifier, its book, and the time of removal, but not its text or note, so that another device cannot restore it by mistake.

The reading log is more detailed than a playback position: it records when a reader was listening and for how long, which over time describes their daily routine. It is stored on the server the reader signs in to. The app limits access to the reader, including an assistant the reader explicitly authorizes as described below. An administrator's own view of other readers remains limited to the optional shared-progress feature, which shows a percentage and a status by mutual opt-in. The server operator also controls the underlying storage and backups.

The server operator controls retention. An OperaLibre administrator can remove a reader account, which deletes its progress, highlights, and reading log. The server operator can remove library files and other stored data directly from the server.

### Optional assistant access

An OperaLibre server owner can enable optional assistant access. This does not by itself give an assistant access to your account. You must create a named access token, choose its permissions, and supply the server address and token to an assistant you choose. Review the selected permissions before connecting; read permissions are initially selected, while permission to get books requires a separate opt-in. This integration reads from your OperaLibre server, not a device-only library.

Depending on the permissions you grant, the assistant can receive:

- library titles, authors, series, and descriptions;
- your current books and listening progress;
- your listening history, including session dates and times, books, duration, playback speed and client type, finished books, statistics, and achievements;
- book text up to the sentence you have reached, where a follow-along map or a chapter-notes transcript is available, and chapter notes for the chapters you have reached; and
- with the separate permission to get books, information about books you own on Audible or Libro.fm and the ability to request or start adding them to your server, subject to your account's access rules.

These permissions support features such as recommendations and recaps. The assistant cannot change your listening progress or access other readers' activity. Information it retrieves leaves your server and goes to the assistant you connect, including the company operating it if you use a hosted service. OperaLibre does not choose that recipient for you. Review the recipient's privacy, processing, retention, and deletion terms before sharing access; it may retain retrieved information in conversation history, logs, or other storage under its own policies.

You can remove an assistant in Settings (or the account menu's assistant controls on the web) to revoke its token and prevent subsequent authenticated requests with that token. Revocation does not recall information already retrieved, cancel a request already authorized, or delete copies held by the assistant or its provider. Deleting server data likewise does not delete those external copies. Use the recipient's own controls or contact it to request deletion. An owner can disable assistant access for the server; this stops access while disabled, but does not revoke existing tokens.

### Optional chapter notes

An OperaLibre server owner can enable optional chapter notes and choose a language model to write them, either a hosted provider such as Anthropic or an endpoint the owner runs. When an administrator makes notes for a book, that book's text or a transcript of its narration is sent from the server to the chosen model, under that provider's own terms. The book's title and author are included; your account, listening progress, and history are not. Transcripts are made on the server itself. Notes and transcripts are kept in the server's data directory until an administrator removes them.

### Optional book gifts (experimental)

Book gifts are an experiment that is off until an OperaLibre server owner turns it on under **Administration → Experiments**. A gift sends one book from that server to one person's phone as a private link. To use gifts, the owner sets up a small gift broker that runs in the owner's own Cloudflare account. The developer does not run a broker. Only the owner can send gifts unless the owner also allows readers to send them, and readers can gift only books they can already open.

When someone creates a gift, the server stores an encrypted preview on the owner's broker. The preview contains the sender's display name, the book's title, author, and description, the cover when it fits, the personal message, the list of included files with their sizes and checksums, and the connection settings the recipient's app needs, which can include temporary relay credentials. The keys that decrypt the preview exist only in the gift link, in the part after `#`, and are not sent to the broker. Anyone who has the link can read the preview and claim the gift once.

The book itself never passes through the broker. When the recipient accepts, the server and the phone exchange connection details through the broker and then connect directly over an encrypted WebRTC connection, or through a TURN relay if the owner set one up. Because of this, network addresses are visible to:

- the broker, which sees the IP addresses of the server and the recipient's phone, along with the connection details they exchange;
- the STUN server the owner configured, by default Cloudflare's `stun.cloudflare.com`, which the server and the phone each contact to learn their public addresses;
- a TURN relay, if the owner adds one, which sees both addresses and carries the encrypted transfer; and
- the recipient's phone, which learns the server's public address, and the server, which learns the phone's. The owner can keep the server's address from recipients by using a TURN relay with **Always use the relay** turned on.

Cloudflare, the STUN provider, and any relay operator handle this information under their own terms.

The broker stops serving the preview once the link expires, after at most 24 hours. The server asks the broker to clear the preview and any queued connection details when the link is revoked or the gift is no longer waiting. The server keeps a record of each gift link, including the book, the sender, the message, and the selected files, in its database until the link has expired or been revoked and the broker has been cleaned up. The broker's secrets are stored in the server's database and therefore in its backups. If the owner turns on **Keep waiting gifts across restarts**, each waiting gift, including the prepared copy of the book and the keys for its link, is also stored in the server's data folder until it is received or expires. The Cloudflare API token an owner pastes to install the broker is used once and is not stored.

If you choose **Copy private gift link**, the complete link goes to the device clipboard. OperaLibre does not read the clipboard automatically. Paste the link into **Open a gift** and check the service address before requesting a preview. The app asks before opening its first gift, and receiving can be turned off again in **Settings → Behavior → Receive book gifts**. An accepted book is saved in the App's private storage as a book on that device, and it stays there after the link expires. A book that has been accepted cannot be taken back by the sender.

## Disclosure and third parties

The App sends information only as needed to services you choose or that are required to deliver the App:

- **Your selected OperaLibre server.** Information described above is sent directly to that server for app functionality.
- **A server owner's gift broker and connection servers.** If you send or receive a book gift, the owner's Cloudflare broker, STUN server, and any TURN relay receive the information described under Optional book gifts (experimental).
- **Your chosen assistant.** If you connect one, the selected assistant and its provider can receive the information permitted by your token, as described under Optional assistant access. Their own practices govern processing and retention of received copies.
- **Apple.** Apple may process App Store, download, purchase, diagnostic, or device information independently under Apple’s own privacy policies. The developer does not control information Apple processes independently.

The App does not integrate third-party advertising networks, data brokers, or behavioral analytics services. The developer does not sell or rent personal information.

## Security

The App uses the connection method configured for the server you select. HTTPS encrypts information in transit and should be used for any server accessible over the public internet. A server configured with plain HTTP does not encrypt traffic; plain HTTP should be limited to trusted local or private networks.

Authentication tokens and offline media stored on your device are protected by the security features provided by your device and operating system. No method of electronic storage or transmission is completely secure.

Server operators are responsible for securing, updating, backing up, and controlling access to their servers.

## Your choices and deletion

You can:

- decline local-network access in your device settings, although local servers may then be unavailable;
- sign out or change the selected server;
- delete downloaded books and imported on-device books in the App;
- turn off receiving book gifts in **Settings → Behavior → Receive book gifts**;
- uninstall the App to remove its locally stored data, subject to normal device backup behavior;
- ask the operator of an OperaLibre server to delete your reader account, listening progress, and reading log.

Because the developer does not receive or centrally store your server account or listening data, requests concerning data held by a self-hosted server must be directed to that server’s operator.

## Children’s privacy

OperaLibre is not directed to children under 13, and the developer does not knowingly collect personal information from children through a developer-operated service. A parent, guardian, or server operator who provides access to a child is responsible for configuring and supervising that account and server.

## International use

The location in which connected data is processed depends on the location of the server you select and its operator. The developer does not centrally transfer App account or listening data between countries.

## Changes to this policy

This policy may be updated when the App’s features or data practices change. The updated policy will be posted on this page with a revised “Last updated” date.

## Contact

OperaLibre is developed by Donovan Montoya. For privacy questions about the App itself, open a request through the [OperaLibre issue tracker](https://github.com/DonovanMontoya/OperaLibre/issues). Do not include passwords, authentication tokens, audiobook files, or other sensitive information in a public issue.

For information stored on an OperaLibre server, contact the person or organization that operates that server.
