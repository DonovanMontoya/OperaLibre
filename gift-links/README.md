# Gift links

This static Cloudflare deployment serves only gift.operalibre.com. The main website and individual gift brokers deploy separately. Keep scripts, analytics, redirects and URL rewriting off this host. A fragment can contain the entire invitation. Never use a real one in diagnostics.

Deploy with `npx wrangler deploy --config gift-links/wrangler.toml` from the repository root in the account that owns operalibre.com. Check that `/gift` and `/.well-known/apple-app-site-association` return 200 over HTTPS without redirects. The association must return application/json and match the signed app identifier. Check Apple's copy at https://app-site-association.cdn-apple.com/a/v1/gift.operalibre.com before testing a fresh install.

Enable Associated Domains on the iOS app identifier and refresh signing profiles if needed. Test a link from Messages with the installed app stopped and running. Confirm that the preview opens, no book arrives before acceptance, and the sender can revoke the invitation. Direct links are on by default. Set `VITE_DIRECT_GIFT_LINKS=false` when building the sending frontend to use only the original broker URL. The original link also works through manual entry.

Android releases are unsigned. Only publish assetlinks.json and add the corresponding verified /gift intent filter once a stable release certificate is available. Never associate a debug key.
