use super::*;
use crate::admin_models::GiftSharingConfig;
use serde_json::{Value, json};

const CONFIG: &str = "/api/admin/shares/config";
const FAILED: &str = "Gift setup could not be confirmed. Check your connection and permissions.";
#[derive(Default)]
pub(super) struct Setup {
    busy: bool,
    ice: IceEdit,
    token: TextEdit,
    account: TextEdit,
    confirm: Option<Action>,
    result: String,
    retain: Option<bool>,
    auto: Option<bool>,
}
#[derive(Default)]
struct IceEdit {
    replace: bool,
    stun: TextEdit,
    turn: TextEdit,
    secret: TextEdit,
    allow: bool,
    require: bool,
}

impl IceEdit {
    fn payload(&self) -> Result<Option<Value>, &'static str> {
        if !self.replace {
            return Ok(None);
        }
        let mut servers = Vec::new();
        let valid = |url: &str, turn: bool| {
            let host = if turn {
                url.strip_suffix("?transport=udp")
            } else {
                Some(url)
            };
            host.and_then(|v| v.rsplit_once(':'))
                .is_some_and(|(_, port)| port.parse::<u16>().is_ok_and(|n| n != 0))
                && super::transport::is_turn(url).is_ok_and(|v| v == turn)
        };
        if !self.stun.text.is_empty() {
            if !valid(&self.stun.text, false) {
                return Err("Use a UDP STUN address with a port.");
            }
            servers.push(json!({"urls":[self.stun.text]}))
        }
        if self.allow {
            if !valid(&self.turn.text, true) {
                return Err("Use a TURN address with an explicit port and ?transport=udp.");
            }
            let secret = &self.secret.text;
            if !(32..=512).contains(&secret.len()) || !secret.bytes().all(|b| b.is_ascii_graphic())
            {
                return Err("Enter the full 32–512 character TURN REST secret without spaces.");
            }
            servers.push(json!({"urls":[self.turn.text],"turnRestSecret":secret}));
        } else if !self.turn.text.is_empty() || !self.secret.text.is_empty() || self.require {
            return Err("Allow relay before configuring TURN.");
        }
        Ok(Some(
            json!({"iceServers":servers,"relayAllowed":self.allow,"requireRelay":self.require}),
        ))
    }

    fn view(&self, p: &Palette) -> El {
        let editing = self.replace;
        let mut panel = col().gap(8.).w_full().child(secondary_button(
            "gift-ice-edit",
            if editing {
                "Keep saved connection servers"
            } else {
                "Replace connection servers"
            },
            None,
            editing,
            p,
            move |s| {
                s.gifts.owner.ice = IceEdit {
                    replace: !editing,
                    ..Default::default()
                }
            },
        ));
        if !editing {
            return panel;
        }
        panel=panel.child(hint("Saving replaces all existing STUN and TURN servers, including a Cloudflare relay. Empty fields remove them.",p))
            .child(field("gift-stun","Optional STUN address (stun:host:3478)",&self.stun,false,p,|s|&mut s.gifts.owner.ice.stun))
            .child(secondary_button("gift-ice-allow",if self.allow{"✓ Allow relay"}else{"Allow relay"},None,self.allow,p,|s|{
                let ice=&mut s.gifts.owner.ice;
                ice.allow = !ice.allow;
                if !ice.allow{ice.require=false;ice.turn=TextEdit::default();ice.secret=TextEdit::default()}
            }));
        if self.allow {
            panel = panel
                .child(field(
                    "gift-turn",
                    "TURN address (turn:host:3478?transport=udp)",
                    &self.turn,
                    false,
                    p,
                    |s| &mut s.gifts.owner.ice.turn,
                ))
                .child(field(
                    "gift-turn-secret",
                    "TURN REST shared secret",
                    &self.secret,
                    true,
                    p,
                    |s| &mut s.gifts.owner.ice.secret,
                ))
                .child(secondary_button(
                    "gift-ice-only",
                    if self.require {
                        "✓ Require relay"
                    } else {
                        "Require relay"
                    },
                    None,
                    self.require,
                    p,
                    |s| s.gifts.owner.ice.require = !s.gifts.owner.ice.require,
                ))
        }
        panel
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Install,
    Relay,
    Save,
    Check,
    Recover,
    Cleanup,
    Abandon,
    Remove,
    Refresh,
}
use Action::*;

fn installation(token: &str, account: &str, relay: bool) -> Result<Value, &'static str> {
    let token = token.trim();
    if !(20..=512).contains(&token.len()) || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("Paste the complete Cloudflare token.");
    }
    let mut body = json!({"apiToken":token});
    if relay {
        body["relayOnly"] = true.into()
    }
    let account = account.trim();
    if !account.is_empty() {
        if account.len() != 32 || !account.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err("Check the 32-character Cloudflare account ID.");
        }
        body["accountId"] = account.into()
    }
    Ok(body)
}

fn report(action: Action, value: &Value) -> Result<String, String> {
    let count = |key: &str, max| value[key].as_u64().filter(|n| *n <= max).ok_or(FAILED);
    let route = |key: &str| match value[key].as_str() {
        Some("working") => Ok("working"),
        Some("notConfigured") => Ok("not configured"),
        Some("refused") => Ok("refused"),
        Some("noAnswer") => Ok("no answer"),
        Some("notChecked") => Ok("not checked"),
        _ => Err(FAILED),
    };
    Ok(match action {
        Check => {
            let broker = match value["broker"].as_str() {
                Some("ready") => "ready",
                Some("secretRejected") => "secret rejected",
                Some("unexpected") => "unexpected response",
                Some("unreachable") => "unreachable",
                _ => return Err(FAILED.into()),
            };
            format!(
                "Broker {broker} · Relay {} · Public address {}",
                route("relay")?,
                route("publicAddress")?
            )
        }
        Cleanup => format!(
            "{} cleaned up · {} pending",
            count("completed", 8192)?,
            count("pending", 8192)?
        ),
        Recover => format!(
            "{} recovered · {} active · {} pending",
            count("recovered", 256)?,
            count("alreadyActive", 256)?,
            count("pending", 256)?
        ),
        Abandon => format!(
            "{} abandoned · {} completed · {} pending",
            count("abandoned", 8192)?,
            count("completed", 8192)?,
            count("pending", 8192)?
        ),
        _ => return Err(FAILED.into()),
    })
}

fn perform(
    session: &Session,
    action: Action,
    body: Value,
) -> Result<(String, Option<GiftSharingConfig>), String> {
    if !session.normalized_base().starts_with("https://") {
        return Err(FAILED.into());
    }
    let config: GiftSharingConfig = match action {
        Refresh => admin_api::get_gift_config(session)?,
        Install | Relay => {
            admin_api::auth_post_json(session, "/api/admin/shares/config/cloudflare", &body, 120)?
        }
        Save => admin_api::auth_put_json(session, CONFIG, &body, 30)?,
        Remove => {
            admin_api::auth_delete_ok(session, CONFIG, 30)?;
            GiftSharingConfig::default()
        }
        _ => {
            let path = match action {
                Check => "check",
                Cleanup => "cleanup",
                Recover => "recover",
                Abandon => "abandon",
                _ => unreachable!(),
            };
            let value: Value =
                admin_api::auth_post_json(session, &format!("{CONFIG}/{path}"), &body, 120)?;
            return Ok((report(action, &value)?, None));
        }
    };
    if config.broker_origin.as_deref().is_some_and(|v| !origin(v))
        || config.configured && config.broker_origin.is_none()
    {
        return Err(FAILED.into());
    }
    Ok((
        if config.configured {
            "Gift setup saved."
        } else {
            "No broker configured."
        }
        .into(),
        Some(config),
    ))
}

fn run(s: &mut AppState, action: Action) {
    let (Some(session), Some(handle)) = (s.session.clone(), s.handle.clone()) else {
        return;
    };
    if s.demo_mode
        || !session.normalized_base().starts_with("https://")
        || !s.user.as_ref().is_some_and(|u| u.is_owner)
    {
        return;
    }
    let setup = &mut s.gifts.owner;
    if setup.busy {
        return;
    }
    if matches!(action, Remove | Abandon | Install | Relay | Save) && setup.confirm != Some(action)
    {
        setup.confirm = Some(action);
        return;
    }
    setup.confirm = None;
    let body = match action {
        Install | Relay => {
            let token = std::mem::take(&mut setup.token);
            match installation(&token.text, &setup.account.text, action == Relay) {
                Ok(body) => body,
                Err(e) => {
                    setup.result = e.into();
                    return;
                }
            }
        }
        Save => {
            let Some(cfg) = &s.admin.gift_config else {
                return;
            };
            let Some(broker) = cfg.broker_origin.as_deref().filter(|v| origin(v)) else {
                return;
            };
            let retain = setup.retain.unwrap_or(cfg.retain_sender_state);
            let mut payload = json!({"brokerOrigin":broker,"ownerControlsBroker":true,"allowReaders":s.admin.gift_allow_readers,"retainSenderState":retain,"autoRecoverSenders":retain && setup.auto.unwrap_or(cfg.auto_recover_senders)});
            match setup.ice.payload() {
                Ok(Some(ice)) => payload["connectivity"] = ice,
                Ok(None) => {}
                Err(message) => {
                    setup.result = message.into();
                    return;
                }
            }
            setup.ice = IceEdit::default();
            payload
        }
        Abandon => json!({"confirmAbandon":true}),
        _ => json!({}),
    };
    setup.busy = true;
    std::thread::spawn(move || {
        let result = perform(&session, action, body);
        let status = admin_api::get_book_gifts(&session).ok();
        update_for_session(&handle, session, move |s, _| {
            s.admin.book_gifts = status;
            let setup = &mut s.gifts.owner;
            setup.busy = false;
            match result {
                Ok((message, cfg)) => {
                    setup.result = message;
                    if let Some(cfg) = cfg {
                        setup.retain = None;
                        setup.auto = None;
                        s.admin.gift_allow_readers = cfg.allow_readers;
                        s.admin.gift_broker_input =
                            TextEdit::new(cfg.broker_origin.clone().unwrap_or_default());
                        s.admin.gift_secret_input = TextEdit::default();
                        s.admin.gift_config = Some(cfg);
                    }
                }
                Err(_) => setup.result = FAILED.into(),
            }
        })
    });
}

pub(super) fn settings(s: &AppState, p: &Palette) -> El {
    let setup = &s.gifts.owner;
    let mut panel = col().w_full().gap(8.).child(
        text("Sharing setup")
            .font(ty::body_medium())
            .color(p.primary),
    );
    if !s
        .session
        .as_ref()
        .is_some_and(|v| v.normalized_base().starts_with("https://"))
    {
        return panel.child(hint("Connect directly over HTTPS to configure gifts.", p));
    }
    if setup.busy {
        return panel.child(hint("Contacting your server…", p));
    }
    let button = |key: &str, label: &str, action| {
        secondary_button(key, label, None, false, p, move |s| run(s, action))
    };
    if let Some(action) = setup.confirm {
        return panel.child(hint(match action{
            Remove=>"Remove the saved broker and credentials?",
            Abandon=>"Permanently abandon retained senders and revoke their invitations?",
            Install=>"Install a Worker in your Cloudflare account with this one-time token?",
            Relay=>"Create a TURN key in your Cloudflare account? Relay traffic can incur fees.",
            Save if setup.ice.replace=>"Confirm you control this broker and want to replace all saved connection servers and relay credentials.",
            _=>"Confirm you control this broker and want to update sender settings."
        },p)).child(row().gap(8.).child(button("gift-confirm","Confirm",action)).child(secondary_button("gift-back","Cancel",None,false,p,|s|{s.gifts.owner.confirm=None;s.gifts.owner.token=TextEdit::default();s.gifts.owner.ice.secret=TextEdit::default()})));
    }
    if !setup.result.is_empty() {
        panel = panel.child(hint(&setup.result, p))
    }
    if !s.admin.book_gifts.as_ref().is_some_and(|v| v.enabled) {
        return panel
            .child(button("gift-refresh", "Check setup", Refresh))
            .child(secondary_button(
                "gift-enable",
                "Enable book gifts",
                None,
                false,
                p,
                |s| s.admin_toggle_book_gifts(true),
            ));
    }
    let config = s.admin.gift_config.as_ref().filter(|v| v.configured);
    let relay = config.is_some();
    let url = if relay {
        "https://dash.cloudflare.com/profile/api-tokens"
    } else {
        "https://dash.cloudflare.com/profile/api-tokens?permissionGroupKeys=%5B%7B%22key%22%3A%22workers_scripts%22%2C%22type%22%3A%22edit%22%7D%5D&accountId=*&zoneId=all&name=OperaLibre%20book%20gifts"
    };
    panel=panel.child(hint(if relay{"For an optional relay, create a separate token with Cloudflare Realtime Edit permission."}else{"Create a token with Workers Scripts Edit permission. Your server uses it once to install the broker."},p))
    .child(el().key("gift-token-page").role("button").label("Create Cloudflare token").focusable(true).on_press_tx(move|_:&mut AppState,tx|{let _=tx.open_url(url);}).child(text("Create Cloudflare token ↗").color(p.accent)))
    .child(field("gift-cloudflare-token","Cloudflare API token",&setup.token,true,p,|s|&mut s.gifts.owner.token))
    .child(field("gift-account","Account ID (optional)",&setup.account,false,p,|s|&mut s.gifts.owner.account))
    .child(row().flex_wrap().gap(8.).child(if relay{button("gift-relay","Set up relay",Relay)}else{button("gift-install","Install broker",Install)}).child(button("gift-refresh","Refresh setup",Refresh)));
    if let Some(cfg) = config {
        panel = panel.child(setup.ice.view(p));
        let retain = setup.retain.unwrap_or(cfg.retain_sender_state);
        let auto = retain && setup.auto.unwrap_or(cfg.auto_recover_senders);
        panel = panel
            .child(hint(
                cfg.broker_origin
                    .as_deref()
                    .filter(|v| origin(v))
                    .unwrap_or("Broker configured"),
                p,
            ))
            .child(
                row()
                    .gap(8.)
                    .flex_wrap()
                    .child(secondary_button(
                        "gift-retain",
                        if retain {
                            "✓ Keep sender state"
                        } else {
                            "Keep sender state"
                        },
                        None,
                        retain,
                        p,
                        move |s| s.gifts.owner.retain = Some(!retain),
                    ))
                    .children(retain.then(|| {
                        secondary_button(
                            "gift-auto",
                            if auto {
                                "✓ Auto-recover"
                            } else {
                                "Auto-recover"
                            },
                            None,
                            auto,
                            p,
                            move |s| s.gifts.owner.auto = Some(!auto),
                        )
                    }))
                    .child(button("gift-save", "Save sender settings", Save)),
            )
            .child(
                row()
                    .gap(8.)
                    .flex_wrap()
                    .child(button("gift-check", "Check connection", Check))
                    .child(button("gift-cleanup", "Retry cleanup", Cleanup))
                    .child(button("gift-recover", "Recover senders", Recover))
                    .child(button("gift-abandon", "Abandon senders", Abandon))
                    .child(button("gift-remove", "Remove setup", Remove)),
            );
    }
    panel
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ice_credentials_are_only_sent_for_explicit_replacement() {
        let mut ice = IceEdit {
            secret: TextEdit::new("x".repeat(32)),
            turn: TextEdit::new("turn:relay.invalid:3478?transport=udp"),
            ..Default::default()
        };
        assert_eq!(ice.payload().unwrap(), None);
        ice.replace = true;
        assert!(ice.payload().is_err());
        ice.allow = true;
        ice.require = true;
        ice.stun = TextEdit::new("stun:stun.invalid:3478");
        let body = ice.payload().unwrap().unwrap();
        assert_eq!(body["requireRelay"], true);
        assert_eq!(body["iceServers"][1]["turnRestSecret"], "x".repeat(32));
        ice.turn = TextEdit::new("turn:relay.invalid:3478?transport=tcp");
        assert!(ice.payload().is_err());
    }
    #[test]
    fn setup_payload_and_reports_exclude_untrusted_fields() {
        assert_eq!(
            installation(&"a".repeat(32), "", true).unwrap(),
            json!({"apiToken":"a".repeat(32),"relayOnly":true})
        );
        assert!(installation("short", "", false).is_err());
        assert!(
            report(
                Check,
                &json!({"broker":"secret","relay":"working","publicAddress":"working"})
            )
            .is_err()
        );
        assert!(
            report(
                Recover,
                &json!({"recovered":257,"alreadyActive":0,"pending":0})
            )
            .is_err()
        );
        assert_eq!(
            report(
                Recover,
                &json!({"recovered":2,"alreadyActive":1,"pending":0,"token":"secret"})
            )
            .unwrap(),
            "2 recovered · 1 active · 0 pending"
        );
    }
}
