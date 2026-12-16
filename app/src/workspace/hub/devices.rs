//! Device management uses a short-lived control connection. Pairing needs
//! revision 30 and policy reporting needs 39. Keep the workspace, including
//! its revision-sensitive close and undo calls, on its original revision.

use std::time::Duration;

use cxx_qt_lib::QString;
use rex_client::{ClientInfo, Control, Endpoint};
use serde_json::{Value, json};

use super::{CloseUnlessKept, Hub, connection_token, tracked};

const CHANGED: &str = "The server connection changed. Refresh to check this device again.";
const STALE: &str = "The pairing request changed. Refresh before continuing.";
const RESTRICTED: &str = "Device policy does not allow pairing.";
const UNAVAILABLE: &str = "Could not check device settings on this server.";

impl Hub {
    pub(super) fn devices_request(&self, id: String, host: &str, params: Value) {
        let target = self
            .slot(host)
            .filter(|s| s.phase == "online" && params["connection"] == connection_token(s.generation, s.connection))
            .and_then(|s| Some((s.control.clone()?, s.endpoint.clone()?, s.status["instance_id"].clone())));
        let qt = self.qt.clone();
        tokio::spawn(async move {
            let result = match target {
                Some((control, endpoint, instance)) if !control.is_closed() && instance.is_string() => {
                    devices(control, endpoint, instance, params).await
                }
                _ => Err(CHANGED),
            };
            let ok = result.is_ok();
            let reply = result.unwrap_or_else(|error| json!({"error": error}));
            let _ = qt.queue(move |ws| ws.reply(QString::from(&id), ok, QString::from(&reply.to_string())));
        });
    }
}

async fn devices(
    workspace: Control,
    endpoint: Endpoint,
    instance: Value,
    params: Value,
) -> Result<Value, &'static str> {
    let unix = matches!(endpoint, Endpoint::Unix(_));
    let revision = workspace.server_revision().min(39);
    if revision < 30 || (!unix && revision < 39) {
        return Err(UNAVAILABLE);
    }
    let info = ClientInfo {
        kind: "cli".into(),
        platform: "linux".into(),
        name: "Little Arms settings".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        label: None,
    };
    let connect = tracked(Control::connect_at_revision(&endpoint, info, revision));
    let (control, welcome, _events) = tokio::time::timeout(Duration::from_secs(10), connect)
        .await
        .map_err(|_| UNAVAILABLE)?
        .map_err(|_| UNAVAILABLE)?;
    let _guard = CloseUnlessKept(Some(control.clone()));
    let status = control
        .call("server.status", json!({}))
        .await
        .map_err(|_| UNAVAILABLE)?;
    if workspace.is_closed() || welcome.api_revision != revision || status["instance_id"] != instance {
        return Err(CHANGED);
    }

    let policy = &status["device_policy"];
    let mut result = json!({"policy": policy});
    // Only a Unix socket may manage devices. A saved web address is
    // shareable without starting a pairing window or granting any access.
    if unix {
        result["pairing"] = status["pairing"].clone();
    }
    if params["op"] == "status" {
        return Ok(result);
    }
    let (method, args) = pairing_action(&result["pairing"], policy, &params)?;
    // Opening the pairing network can take up to thirty seconds. Never
    // retry an uncertain action or forward a peer's free-form error (which
    // could include an invitation) to a log or notice.
    let value = control
        .with_timeout(Duration::from_secs(35))
        .call(method, args)
        .await
        .map_err(|_| {
            if method == "server.pairing.open" {
                "Pairing couldn’t start. Check the server’s network and device policy, then refresh."
            } else {
                "Couldn’t verify the change. Refresh to check paired devices."
            }
        })?;
    result["pairing"] = value["pairing"].clone();
    if method == "server.pairing.open" {
        let link = value["link"]
            .as_str()
            .filter(|s| s.starts_with("rex://pair?") && s.len() <= 2048 && !s.chars().any(char::is_whitespace))
            .ok_or(UNAVAILABLE)?;
        result["link"] = link.into();
    }
    Ok(result)
}

// Confirm the request currently shown to the user, even if the same
// device asked again in the interval between two status polls.
fn pairing_action(pairing: &Value, policy: &Value, params: &Value) -> Result<(&'static str, Value), &'static str> {
    if !pairing["state"].is_string() {
        return Err(UNAVAILABLE);
    }
    let op = params["op"].as_str().ok_or(STALE)?;
    if matches!(op, "open" | "confirm")
        && !policy.is_null()
        && (policy["untrusted"] == true
            || policy["remote_access"]["allowed"] != true
            || policy["pairing"]["allowed"] != true)
    {
        return Err(RESTRICTED);
    }
    let id = &params["device_id"];
    match op {
        "open" if pairing["open_until"].is_null() && pairing["request"].is_null() => {
            Ok(("server.pairing.open", json!({})))
        }
        "close" if pairing["open_until"].is_string() && pairing["open_until"] == params["open_until"] => {
            Ok(("server.pairing.close", json!({})))
        }
        "confirm" | "reject" => {
            let req = &pairing["request"];
            if !id.is_string()
                || req["device_id"] != *id
                || req["code"] != params["code"]
                || !req["code"]
                    .as_str()
                    .is_some_and(|s| s.len() == 6 && s.bytes().all(|b| b.is_ascii_digit()))
                || !req["requested_at"].is_string()
                || req["requested_at"] != params["requested_at"]
            {
                return Err(STALE);
            }
            let method = if op == "confirm" {
                "server.pairing.confirm"
            } else {
                "server.pairing.reject"
            };
            Ok((method, json!({"device_id": id})))
        }
        "remove"
            if id.is_string()
                && pairing["devices"].as_array().is_some_and(|devices| {
                    devices
                        .iter()
                        .any(|d| d["id"] == *id && d["paired_at"] == params["paired_at"])
                }) =>
        {
            Ok(("server.pairing.remove", json!({"device_id": id})))
        }
        _ => Err(STALE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approvals_follow_the_displayed_request_and_current_policy() {
        let mut p = json!({"state":"on","request":{"device_id":"abc","code":"012345","requested_at":"time"}});
        let mut args = p["request"].clone();
        args["op"] = "confirm".into();
        let allowed = json!({"remote_access":{"allowed":true},"pairing":{"allowed":true}});
        assert_eq!(
            pairing_action(&p, &allowed, &args),
            Ok(("server.pairing.confirm", json!({"device_id":"abc"})))
        );
        let blocked = json!({"remote_access":{"allowed":false},"pairing":{"allowed":true}});
        assert_eq!(pairing_action(&p, &blocked, &args), Err(RESTRICTED));
        args["op"] = "reject".into();
        assert!(pairing_action(&p, &blocked, &args).is_ok());
        for key in ["device_id", "code", "requested_at"] {
            let old = p["request"][key].take();
            p["request"][key] = "456789".into();
            assert_eq!(pairing_action(&p, &allowed, &args), Err(STALE));
            p["request"][key] = old;
        }
    }

    #[test]
    fn invitations_and_removals_cannot_replace_other_devices_or_windows() {
        let p = json!({"state":"on","open_until":"later","devices":[{"id":"abc","paired_at":"earlier"}]});
        let blocked = json!({"untrusted":true});
        assert_eq!(pairing_action(&p, &Value::Null, &json!({"op":"open"})), Err(STALE));
        assert_eq!(
            pairing_action(&p, &blocked, &json!({"op":"close","open_until":"different"})),
            Err(STALE)
        );
        assert!(pairing_action(&p, &blocked, &json!({"op":"close","open_until":"later"})).is_ok());
        let mut args = json!({"op":"remove","device_id":"abc","paired_at":"different"});
        assert_eq!(pairing_action(&p, &blocked, &args), Err(STALE));
        args["paired_at"] = "earlier".into();
        assert!(pairing_action(&p, &blocked, &args).is_ok());
        assert_eq!(
            pairing_action(&Value::Null, &Value::Null, &json!({"op":"open"})),
            Err(UNAVAILABLE)
        );
    }
}
