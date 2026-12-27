//! Tests of ports that connect a page to others.

use super::*;
use crate::wire::{PortMessage, Posted, SHARED_PORTS, Window};

impl Running {
    fn post(&mut self, text: &str, ports: &[u32]) {
        self.tell(ToPage::Posted(Box::new(Posted {
            from: Window::Parent,
            site: "https://b.test".into(),
            text: text.into(),
            bytes: Vec::new(),
            ports: ports.to_vec(),
        })));
    }

    fn tell_port(&mut self, port: u32, text: &str, ports: &[u32]) {
        self.tell(ToPage::Port(PortMessage {
            port,
            text: text.into(),
            bytes: Vec::new(),
            ports: ports.to_vec(),
        }));
    }

    /// What the page has said to others since the last time.
    fn sent(&mut self) -> Vec<String> {
        let ports = |ports: Vec<u32>| {
            ports
                .iter()
                .map(|port| format!(" +{}", name(*port)))
                .collect::<String>()
        };
        let said = std::mem::take(&mut self.said).into_iter();
        let said = said.filter_map(|message| match message {
            FromPage::Post(post) => Some(format!("post {}{}", post.text, ports(post.ports))),
            FromPage::Port(message) => {
                let (port, more) = (name(message.port), ports(message.ports));
                Some(format!("{port}: {}{more}", message.text))
            }
            FromPage::ClosePort(port) => Some(format!("close {}", name(port))),
            _ => None,
        });
        said.collect()
    }
}

/// A short name for a port, such as `2` for one of the page itself and `s2` for one that all know.
fn name(port: u32) -> String {
    match port.checked_sub(SHARED_PORTS) {
        Some(shared) => format!("s{shared}"),
        None => port.to_string(),
    }
}

#[test]
fn ports_can_leave_the_page() {
    let mut page = Running::start(
        "<iframe id=f srcdoc=x></iframe><button onclick='inner.port2.postMessage(`more`)'>Say more</button><script>
            const { port1, port2 } = new MessageChannel(), inner = new MessageChannel();
            port2.postMessage('for the page'); port1.postMessage('before'); port1.postMessage('with', [inner.port1]);
            f.contentWindow.postMessage({ port: port2 }, '*', [port2]);
            port1.postMessage('after');
            port1.onmessage = (e) => {
                console.log(JSON.stringify(e.data), e.origin === '', e.ports.length);
                for (const port of e.ports) { port.postMessage('thanks'); port.onmessage = (e) => console.log('inner', e.data); }
                if (e.data === 'end') { port1.postMessage('last'); port1.close(); port1.postMessage('nobody'); }
            };
            inner.port2.onmessage = (e) => console.log('from the first', e.data);
        </script>",
    );
    page.catch_up();
    let wanted = [
        "post {\"port\":[\"p\",0]} +2",
        "2: \"before\"",
        "2: \"with\" +4",
        "2: \"after\"",
    ];
    assert_eq!(page.sent(), wanted);
    let shared = SHARED_PORTS + 8;
    page.tell_port(3, "{\"a\":1}", &[]);
    page.tell_port(3, "\"take it\"", &[shared]);
    page.tell_port(shared, "\"hi\"", &[]);
    page.tell_port(5, "\"back\"", &[]);
    // There are no such ports.
    page.tell_port(9, "\"nobody\"", &[]);
    page.tell_port(3, "\"end\"", &[]);
    page.tell_port(3, "\"nobody\"", &[]);
    page.catch_up();
    let wanted = [
        "\"for the page\" true 0",
        "{\"a\":1} true 0",
        "\"take it\" true 1",
        "inner hi",
        "from the first back",
        "\"end\" true 0",
    ];
    assert_eq!(page.log, wanted.map(|line| format!("log: {line}")));
    assert_eq!(page.sent(), ["s9: \"thanks\"", "2: \"last\"", "close 3"]);
    // The port went away together with a message, so what is said to it from now on does too.
    page.click("Say more");
    assert_eq!(page.sent(), ["4: \"more\""]);
    // This is for the other end, so whoever has that gets it.
    page.tell_port(shared + 1, "\"not here\"", &[]);
    page.catch_up();
    assert_eq!(page.sent(), ["s9: \"not here\""]);
}

#[test]
fn nothing_gets_lost_when_ports_go_on() {
    let mut page = Running::start(
        "<iframe id=f srcdoc=x></iframe><script>
            const wait = () => { const end = performance.now() + 150; while (performance.now() < end); };
            const worker = new Worker(URL.createObjectURL(new Blob([`onmessage = ({ ports: [port] }) => { port.onmessage = (e) => postMessage(e.data + ' ' + e.ports.length); }`])));
            worker.onmessage = (e) => console.log('worker', e.data);
            const kept = [];
            onmessage = ({ data, ports }) => {
                kept.push(...ports);
                console.log(data, ports.length);
                // By the time that this is over, there are messages for the port.
                if (data === 'away') { wait(); f.contentWindow.postMessage('take it', '*', [kept.shift()]); }
                if (data === 'inside') { wait(); worker.postMessage('take it', [kept.shift()]); }
                if (data === 'enough') worker.terminate();
            };
        </script>",
    );
    let [one, two, more] = [2, 5, 6].map(|number| SHARED_PORTS + number);
    page.post("\"these\"", &[one, two]);
    page.tell_port(one, "\"early\"", &[]);
    page.post("\"away\"", &[]);
    page.tell_port(one, "\"late\"", &[more]);
    page.catch_up();
    assert_eq!(page.log, ["log: these 2", "log: away 0"]);
    assert_eq!(
        page.sent(),
        ["post \"take it\" +s2", "s2: \"early\"", "s2: \"late\" +s6"]
    );
    page.tell_port(one, "\"later\"", &[more]);
    page.catch_up();
    assert_eq!(page.sent(), ["s2: \"later\" +s6"]);

    page.log.clear();
    page.tell_port(two, "\"early\"", &[]);
    page.post("\"inside\"", &[]);
    page.tell_port(two, "\"late\"", &[more]);
    page.tell_port(two, "\"later\"", &[]);
    page.catch_up();
    assert_eq!(
        page.log,
        [
            "log: inside 0",
            "log: worker early 0",
            "log: worker late 1",
            "log: worker later 0"
        ]
    );
    page.post("\"enough\"", &[]);
    page.catch_up();
    // The ports of the worker end with it.
    let mut sent = page.sent();
    sent.sort();
    assert_eq!(sent, ["close s5", "close s6"]);
}

#[test]
fn messages_never_go_in_circles() {
    let mut page = Running::start(
        "<script>
            onmessage = ({ ports }) => {
                ports.forEach((port, index) => {
                    port.onmessage = (e) => {
                        console.log(index, e.data);
                        if (e.data < 3) port.postMessage(e.data + 1);
                        if (e.data === 'close') port.close();
                    };
                });
                if (ports.length === 2) ports[0].postMessage(1);
            };
        </script>",
    );
    // Both ends of a pair come here from another page, and find each other without Ocelot.
    let [one, other, inner] = [2, 3, 4].map(|number| SHARED_PORTS + number);
    page.post("\"\"", &[one, other]);
    page.catch_up();
    assert_eq!(page.log, ["log: 1 1", "log: 0 2", "log: 1 3"]);
    assert!(page.sent().is_empty());

    // A port that comes with a message to a closed one belongs to nobody.
    page.tell_port(one, "\"close\"", &[]);
    page.tell_port(one, "\"nobody\"", &[inner]);
    page.tell_port(inner, "\"nobody\"", &[]);
    page.log.clear();
    page.catch_up();
    assert_eq!(page.log, ["log: 0 close"]);
    assert_eq!(page.sent(), ["close s4"]);
}

#[test]
fn messages_keep_their_order() {
    let mut page = Running::start(
        "<script>
            const wait = () => { const end = performance.now() + 150; while (performance.now() < end); };
            const kept = [];
            onmessage = ({ data, ports }) => {
                kept.push(...ports);
                // By the time that this is over, there is another message.
                if (data === 'listen') { kept[0].onmessage = (e) => console.log(e.data); wait(); }
            };
        </script>",
    );
    let port = SHARED_PORTS + 2;
    page.post("\"take it\"", &[port]);
    page.tell_port(port, "\"one\"", &[]);
    page.tell_port(port, "\"two\"", &[]);
    page.post("\"listen\"", &[]);
    page.tell_port(port, "\"three\"", &[]);
    page.catch_up();
    assert_eq!(page.log, ["log: one", "log: two", "log: three"]);
}

#[test]
fn ports_that_nobody_gets_are_closed() {
    let mut page = Running::start(
        "<iframe id=f srcdoc=x></iframe><script>
            const wait = () => { const end = performance.now() + 150; while (performance.now() < end); };
            const give = () => new Worker(URL.createObjectURL(new Blob(['onmessage = ({ data, ports }) => postMessage(data, ports)'])));
            onmessage = ({ data, ports }) => {
                console.log(data);
                const worker = give();
                if (data === 'ended') { worker.terminate(); worker.postMessage('', ports); }
                // The worker sends it back, but has ended by the time that this could get here.
                if (data === 'back') { worker.postMessage('', ports); wait(); worker.terminate(); }
                if (data === 'long') f.contentWindow.postMessage(new Uint8Array(121 << 20), '*', ports);
            };
        </script>",
    );
    let ports = [2, 4, 6].map(|number| SHARED_PORTS + number);
    for (what, port) in ["\"ended\"", "\"back\"", "\"long\""].iter().zip(ports) {
        page.post(what, &[port]);
        page.tell_port(port, "\"nobody\"", &[]);
        page.catch_up();
        let closed = format!("close {}", name(port));
        assert!(page.sent() == [closed], "{what}");
    }
}
