//! Linux: secrets in the Secret Service (`org.freedesktop.secrets` on the session bus), which
//! GNOME Keyring, KWallet and KeePassXC provide. Each is an item in the default keyring, found by
//! its `service` and `account` attributes.
//!
//! With no such service there is nowhere safe to keep a secret: setting one fails and says what
//! to install. It is never written to a file instead.
//!
//! A locked keyring asks the human to unlock it, in its own window. Values cross the session bus
//! as they are (the API's "plain" session), which only this user's processes can listen to; they
//! can ask the keyring itself too.
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;
use zbus::blocking::{Connection, Proxy, connection::Builder};
use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

const BUS: &str = "org.freedesktop.secrets";
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long the human has to answer the keyring's own window.
const PROMPT_TIMEOUT: Duration = Duration::from_secs(120);

/// A secret on the wire: session, parameters (none in a plain session), value, content type.
type Secret = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);

enum Error {
    /// Nothing provides the Secret Service, or there's no session bus to find it on.
    None(String),
    /// The human closed the keyring's window, or didn't answer it.
    Locked,
    Bus(zbus::Error),
}

impl From<zbus::Error> for Error {
    fn from(e: zbus::Error) -> Error {
        let missing = match &e {
            zbus::Error::MethodError(name, ..) => ["org.freedesktop.DBus.Error.ServiceUnknown", "org.freedesktop.DBus.Error.NameHasNoOwner"].contains(&name.as_str()) || name.as_str().starts_with("org.freedesktop.DBus.Error.Spawn"),
            zbus::Error::FDO(f) => matches!(**f, zbus::fdo::Error::ServiceUnknown(_) | zbus::fdo::Error::NameHasNoOwner(_)),
            _ => false,
        };
        if missing { Error::None(e.to_string()) } else { Error::Bus(e) }
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::None(why) => write!(f, "no keyring to keep secrets in: nothing provides the Secret Service ({BUS}). Install and unlock one, such as GNOME Keyring, KWallet or KeePassXC, then try again ({why})"),
            Error::Locked => write!(f, "the keyring is locked: unlock it, then try again"),
            Error::Bus(e) => write!(f, "keyring: {e}"),
        }
    }
}

type R<T> = Result<T, Error>;

pub fn set(service: &str, id: &str, secret: &[u8]) -> Result<(), String> {
    Keyring::open().and_then(|k| k.set(service, id, secret)).map_err(|e| e.to_string())
}

pub fn get(service: &str, id: &str) -> Option<Vec<u8>> {
    Keyring::open().and_then(|k| k.get(service, id)).unwrap_or_else(|e| {
        eprintln!("midnad: reading a secret: {e}");
        None
    })
}

pub fn delete(service: &str, id: &str) {
    if let Err(e) = Keyring::open().and_then(|k| k.delete(service, id)) {
        eprintln!("midnad: removing a secret: {e}");
    }
}

struct Keyring {
    bus: Connection,
    session: OwnedObjectPath,
}

impl Keyring {
    fn open() -> R<Keyring> {
        let bus = Builder::session().and_then(|b| b.method_timeout(TIMEOUT).build()).map_err(|e| Error::None(format!("no session bus: {e}")))?;
        let (_, session): (OwnedValue, OwnedObjectPath) = service(&bus)?.call("OpenSession", &("plain", Value::from("")))?;
        Ok(Keyring { bus, session })
    }

    fn set(&self, service_name: &str, id: &str, secret: &[u8]) -> R<()> {
        let collection = self.collection()?;
        self.unlock(vec![collection.clone()])?;
        let props: HashMap<&str, Value<'_>> = HashMap::from([
            ("org.freedesktop.Secret.Item.Label", Value::from(format!("{service_name}/{id}"))),
            ("org.freedesktop.Secret.Item.Attributes", Value::from(attributes(service_name, id))),
        ]);
        let secret: (&ObjectPath<'_>, &[u8], &[u8], &str) = (&self.session, &[], secret, "application/octet-stream");
        let (_, prompt): (OwnedObjectPath, OwnedObjectPath) = self.proxy(&collection, "org.freedesktop.Secret.Collection")?.call("CreateItem", &(props, secret, true))?;
        self.answer(&prompt).map(drop)
    }

    fn get(&self, service_name: &str, id: &str) -> R<Option<Vec<u8>>> {
        let Some(item) = self.items(service_name, id)?.into_iter().next() else { return Ok(None) };
        let (_, _, value, _): Secret = self.proxy(&item, "org.freedesktop.Secret.Item")?.call("GetSecret", &(&self.session,))?;
        Ok(Some(value))
    }

    fn delete(&self, service_name: &str, id: &str) -> R<()> {
        for item in self.items(service_name, id)? {
            let prompt: OwnedObjectPath = self.proxy(&item, "org.freedesktop.Secret.Item")?.call("Delete", &())?;
            self.answer(&prompt)?;
        }
        Ok(())
    }

    /// The items for a secret (one, unless something else added more), unlocked.
    fn items(&self, service_name: &str, id: &str) -> R<Vec<OwnedObjectPath>> {
        let (mut open, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) = service(&self.bus)?.call("SearchItems", &(attributes(service_name, id),))?;
        if !locked.is_empty() {
            self.unlock(locked.clone())?;
            open.extend(locked);
        }
        Ok(open)
    }

    /// The default keyring, made when there is none (the service asks the human for a password).
    fn collection(&self) -> R<OwnedObjectPath> {
        let s = service(&self.bus)?;
        let c: OwnedObjectPath = s.call("ReadAlias", &("default",))?;
        if c.as_str() != "/" {
            return Ok(c);
        }
        let props: HashMap<&str, Value<'_>> = HashMap::from([("org.freedesktop.Secret.Collection.Label", Value::from("Default"))]);
        let (made, prompt): (OwnedObjectPath, OwnedObjectPath) = s.call("CreateCollection", &(props, "default"))?;
        match self.answer(&prompt)? {
            Some(v) => OwnedObjectPath::try_from(v).map_err(|e| Error::Bus(e.into())),
            None => Ok(made),
        }
    }

    fn unlock(&self, objects: Vec<OwnedObjectPath>) -> R<()> {
        let (_, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) = service(&self.bus)?.call("Unlock", &(objects,))?;
        self.answer(&prompt).map(drop)
    }

    /// Show a prompt the service returned (`/`: none needed) and wait for the human; its result.
    fn answer(&self, prompt: &OwnedObjectPath) -> R<Option<OwnedValue>> {
        if prompt.as_str() == "/" {
            return Ok(None);
        }
        let p = self.proxy(prompt, "org.freedesktop.Secret.Prompt")?;
        let mut done = p.receive_signal("Completed")?;
        let (tx, rx) = mpsc::channel();
        // Ends with the signal, which `Dismiss` brings about too.
        let _ = std::thread::Builder::new().name("keyring-prompt".into()).spawn(move || {
            let _ = tx.send(done.next().and_then(|m| m.body().deserialize::<(bool, OwnedValue)>().ok()));
        });
        p.call::<_, _, ()>("Prompt", &("",))?;
        match rx.recv_timeout(PROMPT_TIMEOUT) {
            Ok(Some((false, result))) => Ok(Some(result)),
            Ok(_) => Err(Error::Locked),
            Err(_) => {
                let _ = p.call::<_, _, ()>("Dismiss", &());
                Err(Error::Locked)
            }
        }
    }

    fn proxy<'a>(&'a self, path: &'a OwnedObjectPath, interface: &'static str) -> R<Proxy<'a>> {
        Ok(Proxy::new(&self.bus, BUS, path, interface)?)
    }
}

fn service(bus: &Connection) -> R<Proxy<'_>> {
    Ok(Proxy::new(bus, BUS, "/org/freedesktop/secrets", "org.freedesktop.Secret.Service")?)
}

fn attributes(service: &str, id: &str) -> HashMap<String, String> {
    HashMap::from([("service".into(), service.into()), ("account".into(), id.into())])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_keyring_says_what_to_install() {
        let e = Error::None("x".into()).to_string();
        assert!(e.contains("Secret Service") && e.contains("GNOME Keyring"), "{e}");
    }

    /// Needs an unlocked keyring on the session bus: `MIDNA_TEST_KEYRING=1` (the Linux workflow
    /// starts GNOME Keyring for it).
    #[test]
    fn a_secret_round_trips_through_the_keyring() {
        if std::env::var_os("MIDNA_TEST_KEYRING").is_none() {
            return;
        }
        let (service, id) = ("com.mrgnhnt.midna.test", format!("t{}", std::process::id()));
        assert_eq!(get(service, &id), None);
        set(service, &id, b"one").unwrap();
        set(service, &id, b"tw\0o").unwrap();
        assert_eq!(get(service, &id).as_deref(), Some(&b"tw\0o"[..]), "replaced, not added");
        assert_eq!(get("com.mrgnhnt.midna.other", &id), None);
        delete(service, &id);
        assert_eq!(get(service, &id), None);
    }
}
