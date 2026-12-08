use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    rc::Rc,
    time::Duration,
};

use rquickjs::{Ctx, Function};
use scraper::{ElementRef, Html, Selector};
use serde::{Deserialize, Serialize};

const CRYPTO_JS_BUNDLE: &str = include_str!("vendor/crypto-js.min.js");

const DEFAULT_USER_AGENT: &str =
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

#[derive(Default)]
pub struct HostState {
    pub logs: Vec<String>,
    pub preferences: HashMap<String, String>,
    pub docs: Vec<Html>,
}

impl HostState {
    pub fn new(preferences: HashMap<String, String>) -> Self {
        Self {
            logs: Vec::new(),
            preferences,
            docs: Vec::new(),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchRequest {
    #[serde(default = "default_method")]
    method: String,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    timeout: Option<u64>,
    #[serde(default)]
    redirect: Option<String>,
}

fn default_method() -> String {
    "GET".to_owned()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FetchResponse {
    ok: bool,
    status: u16,
    status_text: String,
    url: String,
    headers: HashMap<String, String>,
    body: String,
    error: Option<String>,
}

fn execute_fetch(url: &str, opts_json: &str) -> String {
    let req_opts: FetchRequest = serde_json::from_str(opts_json).unwrap_or(FetchRequest {
        method: "GET".to_owned(),
        headers: HashMap::new(),
        body: None,
        timeout: None,
        redirect: None,
    });

    let timeout_secs = req_opts.timeout.unwrap_or(35).clamp(1, 120);
    let max_redirects = match req_opts.redirect.as_deref() {
        Some("manual") | Some("error") => 0,
        _ => 10,
    };

    let agent = ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .max_redirects(max_redirects)
        .build()
        .new_agent();

    let has_ua = req_opts
        .headers
        .keys()
        .any(|k| k.eq_ignore_ascii_case("user-agent"));

    let method = req_opts.method.to_ascii_uppercase();

    let result = match method.as_str() {
        "GET" | "HEAD" | "DELETE" => {
            let mut request = match method.as_str() {
                "HEAD" => agent.head(url),
                "DELETE" => agent.delete(url),
                _ => agent.get(url),
            };
            if !has_ua {
                request = request.header("User-Agent", DEFAULT_USER_AGENT);
            }
            for (k, v) in &req_opts.headers {
                request = request.header(k.as_str(), v.as_str());
            }
            request.call()
        }
        _ => {
            let mut request = match method.as_str() {
                "POST" => agent.post(url),
                "PUT" => agent.put(url),
                "PATCH" => agent.patch(url),
                _ => agent.post(url),
            };
            if !has_ua {
                request = request.header("User-Agent", DEFAULT_USER_AGENT);
            }
            for (k, v) in &req_opts.headers {
                request = request.header(k.as_str(), v.as_str());
            }
            if let Some(body) = req_opts.body.as_deref() {
                request.send(body)
            } else {
                request.send_empty()
            }
        }
    };

    let resp_payload = match result {
        Ok(mut response) => {
            let status = response.status().as_u16();
            let status_text = response
                .status()
                .canonical_reason()
                .unwrap_or("")
                .to_owned();
            let mut headers = HashMap::new();
            for (name, val) in response.headers() {
                if let Ok(text) = val.to_str() {
                    headers.insert(name.as_str().to_ascii_lowercase(), text.to_owned());
                }
            }
            let body = response.body_mut().read_to_string().unwrap_or_default();
            FetchResponse {
                ok: (200..300).contains(&status),
                status,
                status_text,
                url: url.to_owned(),
                headers,
                body,
                error: None,
            }
        }
        Err(err) => FetchResponse {
            ok: false,
            status: 0,
            status_text: String::new(),
            url: url.to_owned(),
            headers: HashMap::new(),
            body: String::new(),
            error: Some(err.to_string()),
        },
    };

    serde_json::to_string(&resp_payload).unwrap_or_else(|e| {
        format!(r#"{{"ok":false,"status":0,"statusText":"","url":"","headers":{{}},"body":"","error":"{e}"}}"#)
    })
}

// =============================================================================
// scraper-backed DOM queries for Seanime's LoadDoc / Doc

fn node_by_id<'a>(doc: &'a Html, id: usize) -> Option<ElementRef<'a>> {
    // NodeId is guaranteed to align with doc.tree traversal; search by index fallback if needed.
    doc.tree
        .nodes()
        .enumerate()
        .find(|(idx, _)| *idx == id)
        .and_then(|(_, node)| ElementRef::wrap(node))
}

fn id_of_node(doc: &Html, el: &ElementRef<'_>) -> Option<usize> {
    let target = el.id();
    doc.tree
        .nodes()
        .enumerate()
        .find(|(_, node)| node.id() == target)
        .map(|(idx, _)| idx)
}

fn push_unique(out: &mut Vec<usize>, seen: &mut HashSet<usize>, id: usize) {
    if seen.insert(id) {
        out.push(id);
    }
}

fn parse_selector(sel: &str) -> Option<Selector> {
    Selector::parse(sel.trim()).ok()
}

fn dom_load(state: &mut HostState, html: &str) -> usize {
    let doc = Html::parse_document(html);
    let idx = state.docs.len();
    state.docs.push(doc);
    idx
}

fn dom_find(state: &HostState, doc_id: usize, ids: &[usize], selector: &str) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let Some(sel) = parse_selector(selector) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    if ids.is_empty() {
        for el in doc.select(&sel) {
            if let Some(id) = id_of_node(doc, &el) {
                push_unique(&mut out, &mut seen, id);
            }
        }
        return out;
    }

    for &node_id in ids {
        let Some(root) = node_by_id(doc, node_id) else {
            continue;
        };
        for el in root.select(&sel) {
            // In CSS/jQuery, `.find()` searches descendants only, excluding self.
            if el.id() == root.id() {
                continue;
            }
            if let Some(id) = id_of_node(doc, &el) {
                push_unique(&mut out, &mut seen, id);
            }
        }
    }
    out
}

fn dom_children(
    state: &HostState,
    doc_id: usize,
    ids: &[usize],
    selector: Option<&str>,
) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let parsed = selector.filter(|s| !s.trim().is_empty()).and_then(parse_selector);
    if selector.is_some_and(|s| !s.trim().is_empty()) && parsed.is_none() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &node_id in ids {
        let Some(root) = node_by_id(doc, node_id) else {
            continue;
        };
        for child in root.children() {
            let Some(el) = ElementRef::wrap(child) else {
                continue;
            };
            if parsed.as_ref().is_none_or(|s| s.matches(&el)) {
                if let Some(id) = id_of_node(doc, &el) {
                    push_unique(&mut out, &mut seen, id);
                }
            }
        }
    }
    out
}

fn dom_parent(
    state: &HostState,
    doc_id: usize,
    ids: &[usize],
    selector: Option<&str>,
) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let parsed = selector.filter(|s| !s.trim().is_empty()).and_then(parse_selector);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &node_id in ids {
        let Some(el) = node_by_id(doc, node_id) else {
            continue;
        };
        if let Some(parent) = el.parent().and_then(ElementRef::wrap) {
            if parsed.as_ref().is_none_or(|s| s.matches(&parent)) {
                if let Some(id) = id_of_node(doc, &parent) {
                    push_unique(&mut out, &mut seen, id);
                }
            }
        }
    }
    out
}

fn dom_parents(
    state: &HostState,
    doc_id: usize,
    ids: &[usize],
    selector: Option<&str>,
) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let parsed = selector.filter(|s| !s.trim().is_empty()).and_then(parse_selector);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &node_id in ids {
        let Some(mut curr) = node_by_id(doc, node_id) else {
            continue;
        };
        while let Some(parent) = curr.parent().and_then(ElementRef::wrap) {
            if parsed.as_ref().is_none_or(|s| s.matches(&parent)) {
                if let Some(id) = id_of_node(doc, &parent) {
                    push_unique(&mut out, &mut seen, id);
                }
            }
            curr = parent;
        }
    }
    out
}

fn dom_closest(state: &HostState, doc_id: usize, ids: &[usize], selector: &str) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let Some(sel) = parse_selector(selector) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &node_id in ids {
        let Some(mut curr) = node_by_id(doc, node_id) else {
            continue;
        };
        loop {
            if sel.matches(&curr) {
                if let Some(id) = id_of_node(doc, &curr) {
                    push_unique(&mut out, &mut seen, id);
                }
                break;
            }
            let Some(parent) = curr.parent().and_then(ElementRef::wrap) else {
                break;
            };
            curr = parent;
        }
    }
    out
}

fn dom_sibling_step(
    state: &HostState,
    doc_id: usize,
    ids: &[usize],
    forward: bool,
    all: bool,
    selector: Option<&str>,
) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let parsed = selector.filter(|s| !s.trim().is_empty()).and_then(parse_selector);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &node_id in ids {
        let Some(el) = node_by_id(doc, node_id) else {
            continue;
        };
        let mut step = if forward { el.next_sibling() } else { el.prev_sibling() };
        while let Some(node) = step {
            if let Some(sib) = ElementRef::wrap(node) {
                if parsed.as_ref().is_none_or(|s| s.matches(&sib)) {
                    if let Some(id) = id_of_node(doc, &sib) {
                        push_unique(&mut out, &mut seen, id);
                    }
                }
                if !all {
                    break;
                }
            }
            step = if forward {
                node.next_sibling()
            } else {
                node.prev_sibling()
            };
        }
    }
    out
}

fn dom_siblings(
    state: &HostState,
    doc_id: usize,
    ids: &[usize],
    selector: Option<&str>,
) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let parsed = selector.filter(|s| !s.trim().is_empty()).and_then(parse_selector);
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for &node_id in ids {
        let Some(el) = node_by_id(doc, node_id) else {
            continue;
        };
        let Some(parent) = el.parent() else {
            continue;
        };
        for child in parent.children() {
            if child.id() == el.id() {
                continue;
            }
            if let Some(sib) = ElementRef::wrap(child) {
                if parsed.as_ref().is_none_or(|s| s.matches(&sib)) {
                    if let Some(id) = id_of_node(doc, &sib) {
                        push_unique(&mut out, &mut seen, id);
                    }
                }
            }
        }
    }
    out
}

fn dom_filter(
    state: &HostState,
    doc_id: usize,
    ids: &[usize],
    selector: &str,
    invert: bool,
) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let Some(sel) = parse_selector(selector) else {
        return if invert { ids.to_vec() } else { Vec::new() };
    };
    ids.iter()
        .copied()
        .filter(|&id| {
            node_by_id(doc, id)
                .map(|el| sel.matches(&el) != invert)
                .unwrap_or(false)
        })
        .collect()
}

fn dom_is(state: &HostState, doc_id: usize, ids: &[usize], selector: &str) -> bool {
    let Some(doc) = state.docs.get(doc_id) else {
        return false;
    };
    let Some(sel) = parse_selector(selector) else {
        return false;
    };
    ids.iter()
        .any(|&id| node_by_id(doc, id).is_some_and(|el| sel.matches(&el)))
}

fn dom_has(state: &HostState, doc_id: usize, ids: &[usize], selector: &str) -> Vec<usize> {
    let Some(doc) = state.docs.get(doc_id) else {
        return Vec::new();
    };
    let Some(sel) = parse_selector(selector) else {
        return Vec::new();
    };
    ids.iter()
        .copied()
        .filter(|&id| {
            node_by_id(doc, id).is_some_and(|el| {
                el.select(&sel).any(|matched| matched.id() != el.id())
            })
        })
        .collect()
}

fn dom_text(state: &HostState, doc_id: usize, ids: &[usize]) -> String {
    let Some(doc) = state.docs.get(doc_id) else {
        return String::new();
    };
    let mut out = String::new();
    for &id in ids {
        if let Some(el) = node_by_id(doc, id) {
            for txt in el.text() {
                out.push_str(txt);
            }
        }
    }
    out
}

fn dom_html(state: &HostState, doc_id: usize, ids: &[usize]) -> Option<String> {
    let doc = state.docs.get(doc_id)?;
    let el = ids.first().and_then(|&id| node_by_id(doc, id))?;
    Some(el.inner_html())
}

fn dom_attr(state: &HostState, doc_id: usize, ids: &[usize], name: &str) -> Option<String> {
    let doc = state.docs.get(doc_id)?;
    let el = ids.first().and_then(|&id| node_by_id(doc, id))?;
    el.value().attr(name).map(str::to_owned)
}

fn dom_attrs(state: &HostState, doc_id: usize, ids: &[usize]) -> HashMap<String, String> {
    let Some(doc) = state.docs.get(doc_id) else {
        return HashMap::new();
    };
    let Some(el) = ids.first().and_then(|&id| node_by_id(doc, id)) else {
        return HashMap::new();
    };
    el.value()
        .attrs()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn dom_root_id(state: &HostState, doc_id: usize) -> Vec<usize> {
    state
        .docs
        .get(doc_id)
        .and_then(|doc| id_of_node(doc, &doc.root_element()))
        .into_iter()
        .collect()
}

pub fn install_host_globals<'js>(
    ctx: &Ctx<'js>,
    state: Rc<RefCell<HostState>>,
) -> rquickjs::Result<()> {
    let globals = ctx.globals();

    // Logging
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_log",
            Function::new(ctx.clone(), move |level: String, msg: String| {
                st.borrow_mut().logs.push(format!("[{level}] {msg}"));
            })?,
        )?;
    }

    // Preferences
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_get_pref",
            Function::new(ctx.clone(), move |key: String| -> Option<String> {
                st.borrow().preferences.get(&key).cloned()
            })?,
        )?;
    }

    // HTTP fetch
    globals.set(
        "__nt_fetch_sync",
        Function::new(ctx.clone(), move |url: String, opts_json: String| -> String {
            execute_fetch(&url, &opts_json)
        })?,
    )?;

    // Sleep
    globals.set(
        "$sleep",
        Function::new(ctx.clone(), move |ms: i64| {
            if ms > 0 {
                std::thread::sleep(Duration::from_millis((ms as u64).min(30_000)));
            }
        })?,
    )?;

    // DOM operations
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_load",
            Function::new(ctx.clone(), move |html: String| -> usize {
                dom_load(&mut st.borrow_mut(), &html)
            })?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_root",
            Function::new(ctx.clone(), move |doc_id: usize| -> String {
                serde_json::to_string(&dom_root_id(&st.borrow(), doc_id)).unwrap_or_else(|_| "[]".into())
            })?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_find",
            Function::new(
                ctx.clone(),
                move |doc_id: usize, ids_json: String, selector: String| -> String {
                    let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                    let out = dom_find(&st.borrow(), doc_id, &ids, &selector);
                    serde_json::to_string(&out).unwrap_or_else(|_| "[]".into())
                },
            )?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_query",
            Function::new(
                ctx.clone(),
                move |doc_id: usize, ids_json: String, op: String, arg: String| -> String {
                    let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                    let opt_arg = (!arg.is_empty()).then_some(arg.as_str());
                    let st_ref = st.borrow();
                    let out: Vec<usize> = match op.as_str() {
                        "children" => dom_children(&st_ref, doc_id, &ids, opt_arg),
                        "parent" => dom_parent(&st_ref, doc_id, &ids, opt_arg),
                        "parents" => dom_parents(&st_ref, doc_id, &ids, opt_arg),
                        "closest" => dom_closest(&st_ref, doc_id, &ids, &arg),
                        "next" => dom_sibling_step(&st_ref, doc_id, &ids, true, false, opt_arg),
                        "nextAll" => dom_sibling_step(&st_ref, doc_id, &ids, true, true, opt_arg),
                        "prev" => dom_sibling_step(&st_ref, doc_id, &ids, false, false, opt_arg),
                        "prevAll" => dom_sibling_step(&st_ref, doc_id, &ids, false, true, opt_arg),
                        "siblings" => dom_siblings(&st_ref, doc_id, &ids, opt_arg),
                        "filter" => dom_filter(&st_ref, doc_id, &ids, &arg, false),
                        "not" => dom_filter(&st_ref, doc_id, &ids, &arg, true),
                        "has" => dom_has(&st_ref, doc_id, &ids, &arg),
                        _ => Vec::new(),
                    };
                    serde_json::to_string(&out).unwrap_or_else(|_| "[]".into())
                },
            )?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_is",
            Function::new(
                ctx.clone(),
                move |doc_id: usize, ids_json: String, selector: String| -> bool {
                    let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                    dom_is(&st.borrow(), doc_id, &ids, &selector)
                },
            )?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_text",
            Function::new(ctx.clone(), move |doc_id: usize, ids_json: String| -> String {
                let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                dom_text(&st.borrow(), doc_id, &ids)
            })?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_html",
            Function::new(
                ctx.clone(),
                move |doc_id: usize, ids_json: String| -> Option<String> {
                    let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                    dom_html(&st.borrow(), doc_id, &ids)
                },
            )?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_attr",
            Function::new(
                ctx.clone(),
                move |doc_id: usize, ids_json: String, name: String| -> Option<String> {
                    let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                    dom_attr(&st.borrow(), doc_id, &ids, &name)
                },
            )?,
        )?;
    }
    {
        let st = Rc::clone(&state);
        globals.set(
            "__nt_dom_attrs",
            Function::new(ctx.clone(), move |doc_id: usize, ids_json: String| -> String {
                let ids: Vec<usize> = serde_json::from_str(&ids_json).unwrap_or_default();
                let attrs = dom_attrs(&st.borrow(), doc_id, &ids);
                serde_json::to_string(&attrs).unwrap_or_else(|_| "{}".into())
            })?,
        )?;
    }

    // Install CryptoJS and JS runtime shims
    ctx.eval::<(), _>(CRYPTO_JS_BUNDLE)?;
    ctx.eval::<(), _>(JS_BOOTSTRAP)?;
    Ok(())
}

const JS_BOOTSTRAP: &str = r#"
(function(global) {
    function formatArgs(args) {
        var parts = [];
        for (var i = 0; i < args.length; i++) {
            var v = args[i];
            if (typeof v === "string") {
                parts.push(v);
            } else {
                try { parts.push(JSON.stringify(v)); } catch (_) { parts.push(String(v)); }
            }
        }
        return parts.join(" ");
    }

    global.console = {
        log: function() { __nt_log("log", formatArgs(arguments)); },
        info: function() { __nt_log("info", formatArgs(arguments)); },
        warn: function() { __nt_log("warn", formatArgs(arguments)); },
        error: function() { __nt_log("error", formatArgs(arguments)); },
        debug: function() { __nt_log("debug", formatArgs(arguments)); }
    };

    global.$getUserPreference = function(key) {
        var v = __nt_get_pref(String(key));
        return v === null || v === undefined ? undefined : v;
    };

    global.$isOffline = function() { return false; };
    global.$toString = function(v) { return v === undefined || v === null ? "" : String(v); };
    global.$toBytes = function(v) {
        var str = global.$toString(v);
        var out = [];
        for (var i = 0; i < str.length; i++) out.push(str.charCodeAt(i) & 0xff);
        return out;
    };
    global.$toError = function(v) { return v instanceof Error ? v : new Error(String(v)); };

    // Base64 helpers (atob / btoa)
    var B64_CHARS = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/=";
    global.btoa = function(input) {
        var str = String(input);
        var output = "";
        for (var block, charCode, idx = 0, map = B64_CHARS;
             str.charAt(idx | 0) || (map = "=", idx % 1);
             output += map.charAt(63 & block >> 8 - idx % 1 * 8)) {
            charCode = str.charCodeAt(idx += 3 / 4);
            if (charCode > 0xFF) throw new Error("btoa: character out of Latin1 range");
            block = block << 8 | charCode;
        }
        return output;
    };
    global.atob = function(input) {
        var str = String(input).replace(/[=]+$/, "");
        var output = "";
        for (var bc = 0, bs, buffer, idx = 0;
             (buffer = str.charAt(idx++));
             ~buffer && (bs = bc % 4 ? bs * 64 + buffer : buffer, bc++ % 4)
                 ? (output += String.fromCharCode(255 & bs >> (-2 * bc & 6))) : 0) {
            buffer = B64_CHARS.indexOf(buffer);
        }
        return output;
    };

    // URLSearchParams & URL polyfill
    function URLSearchParams(init) {
        this._entries = [];
        if (typeof init === "string") {
            var s = init.charAt(0) === "?" ? init.slice(1) : init;
            if (s.length > 0) {
                var pairs = s.split("&");
                for (var i = 0; i < pairs.length; i++) {
                    var eq = pairs[i].indexOf("=");
                    var k = eq >= 0 ? pairs[i].slice(0, eq) : pairs[i];
                    var v = eq >= 0 ? pairs[i].slice(eq + 1) : "";
                    this._entries.push([
                        decodeURIComponent(k.replace(/\+/g, " ")),
                        decodeURIComponent(v.replace(/\+/g, " "))
                    ]);
                }
            }
        } else if (Array.isArray(init)) {
            for (var i = 0; i < init.length; i++) {
                this._entries.push([String(init[i][0]), String(init[i][1])]);
            }
        } else if (init && typeof init === "object") {
            var keys = Object.keys(init);
            for (var i = 0; i < keys.length; i++) {
                this._entries.push([keys[i], String(init[keys[i]])]);
            }
        }
    }
    URLSearchParams.prototype.append = function(k, v) { this._entries.push([String(k), String(v)]); };
    URLSearchParams.prototype.set = function(k, v) {
        var ks = String(k), vs = String(v), replaced = false, next = [];
        for (var i = 0; i < this._entries.length; i++) {
            if (this._entries[i][0] === ks) {
                if (!replaced) { next.push([ks, vs]); replaced = true; }
            } else {
                next.push(this._entries[i]);
            }
        }
        if (!replaced) next.push([ks, vs]);
        this._entries = next;
    };
    URLSearchParams.prototype.get = function(k) {
        var ks = String(k);
        for (var i = 0; i < this._entries.length; i++) {
            if (this._entries[i][0] === ks) return this._entries[i][1];
        }
        return null;
    };
    URLSearchParams.prototype.getAll = function(k) {
        var ks = String(k), out = [];
        for (var i = 0; i < this._entries.length; i++) {
            if (this._entries[i][0] === ks) out.push(this._entries[i][1]);
        }
        return out;
    };
    URLSearchParams.prototype.has = function(k) { return this.get(k) !== null; };
    URLSearchParams.prototype.delete = function(k) {
        var ks = String(k);
        this._entries = this._entries.filter(function(p) { return p[0] !== ks; });
    };
    URLSearchParams.prototype.forEach = function(cb) {
        for (var i = 0; i < this._entries.length; i++) cb(this._entries[i][1], this._entries[i][0], this);
    };
    URLSearchParams.prototype.toString = function() {
        return this._entries.map(function(p) {
            return encodeURIComponent(p[0]) + "=" + encodeURIComponent(p[1]);
        }).join("&");
    };
    global.URLSearchParams = URLSearchParams;

    function URL(raw, base) {
        var str = String(raw);
        if (base !== undefined && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(str)) {
            var b = new URL(String(base));
            if (str.indexOf("//") === 0) {
                str = b.protocol + str;
            } else if (str.charAt(0) === "/") {
                str = b.origin + str;
            } else {
                var dir = b.pathname.replace(/\/[^\/]*$/, "/");
                str = b.origin + dir + str;
            }
        }
        var m = str.match(/^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^\/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/);
        if (!m) throw new TypeError("Invalid URL: " + str);
        this.protocol = m[1];
        this.host = m[2];
        var hostParts = this.host.split(":");
        this.hostname = hostParts[0];
        this.port = hostParts[1] || "";
        this.origin = this.protocol + "//" + this.host;
        this.pathname = m[3] || "/";
        this.search = m[4] || "";
        this.hash = m[5] || "";
        this.searchParams = new URLSearchParams(this.search);
    }
    URL.prototype.toString = function() {
        var q = this.searchParams.toString();
        var search = q ? "?" + q : "";
        return this.origin + this.pathname + search + this.hash;
    };
    global.URL = URL;

    function FormData() { this._entries = []; }
    FormData.prototype.append = function(k, v) { this._entries.push([String(k), String(v)]); };
    FormData.prototype.set = function(k, v) {
        var ks = String(k), vs = String(v);
        this._entries = this._entries.filter(function(p) { return p[0] !== ks; });
        this._entries.push([ks, vs]);
    };
    FormData.prototype.get = function(k) {
        var ks = String(k);
        for (var i = 0; i < this._entries.length; i++) if (this._entries[i][0] === ks) return this._entries[i][1];
        return null;
    };
    global.FormData = FormData;

    // Fetch API matching Seanime's sync text()/json() on resolved Response
    global.fetch = function(input, init) {
        return new Promise(function(resolve, reject) {
            try {
                var url = typeof input === "string" ? input : String(input && input.url ? input.url : input);
                var opts = init || {};
                var headers = {};
                if (opts.headers) {
                    if (typeof opts.headers.forEach === "function") {
                        opts.headers.forEach(function(v, k) { headers[k] = String(v); });
                    } else {
                        var keys = Object.keys(opts.headers);
                        for (var i = 0; i < keys.length; i++) {
                            headers[keys[i]] = String(opts.headers[keys[i]]);
                        }
                    }
                }
                var body = null;
                if (opts.body !== undefined && opts.body !== null) {
                    if (opts.body instanceof URLSearchParams) {
                        body = opts.body.toString();
                        if (!headers["Content-Type"] && !headers["content-type"]) {
                            headers["Content-Type"] = "application/x-www-form-urlencoded;charset=UTF-8";
                        }
                    } else if (opts.body instanceof FormData) {
                        var p = new URLSearchParams(opts.body._entries);
                        body = p.toString();
                        if (!headers["Content-Type"] && !headers["content-type"]) {
                            headers["Content-Type"] = "application/x-www-form-urlencoded;charset=UTF-8";
                        }
                    } else {
                        body = String(opts.body);
                    }
                }
                var reqJson = JSON.stringify({
                    method: opts.method ? String(opts.method).toUpperCase() : "GET",
                    headers: headers,
                    body: body,
                    timeout: opts.timeout || null,
                    redirect: opts.redirect || null
                });
                var res = JSON.parse(__nt_fetch_sync(url, reqJson));
                if (res.error) {
                    reject(new Error(res.error));
                    return;
                }
                var bodyText = res.body || "";
                var headerObj = {};
                var srcHeaders = res.headers || {};
                var hkeys = Object.keys(srcHeaders);
                for (var j = 0; j < hkeys.length; j++) {
                    headerObj[hkeys[j].toLowerCase()] = srcHeaders[hkeys[j]];
                }
                Object.defineProperty(headerObj, "get", {
                    value: function(name) { return headerObj[String(name).toLowerCase()] || null; }
                });
                Object.defineProperty(headerObj, "has", {
                    value: function(name) { return Object.prototype.hasOwnProperty.call(headerObj, String(name).toLowerCase()); }
                });
                resolve({
                    ok: !!res.ok,
                    status: res.status,
                    statusText: res.statusText || "",
                    url: res.url || url,
                    headers: headerObj,
                    text: function() { return bodyText; },
                    json: function() { return JSON.parse(bodyText); }
                });
            } catch (err) {
                reject(err);
            }
        });
    };

    // LoadDoc / Doc selection wrapper
    function makeSelection(docId, ids) {
        var idsJson = JSON.stringify(ids);
        var sel = {
            _docId: docId,
            _ids: ids,
            length: function() { return ids.length; },
            find: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_find(docId, idsJson, String(s))));
            },
            children: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "children", s ? String(s) : "")));
            },
            parent: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "parent", s ? String(s) : "")));
            },
            parents: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "parents", s ? String(s) : "")));
            },
            closest: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "closest", String(s))));
            },
            next: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "next", s ? String(s) : "")));
            },
            nextAll: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "nextAll", s ? String(s) : "")));
            },
            prev: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "prev", s ? String(s) : "")));
            },
            prevAll: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "prevAll", s ? String(s) : "")));
            },
            siblings: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "siblings", s ? String(s) : "")));
            },
            filter: function(s) {
                if (typeof s === "function") {
                    var matched = [];
                    for (var i = 0; i < ids.length; i++) {
                        var el = makeSelection(docId, [ids[i]]);
                        if (s(i, el)) matched.push(ids[i]);
                    }
                    return makeSelection(docId, matched);
                }
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "filter", String(s))));
            },
            not: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "not", String(s))));
            },
            is: function(s) { return __nt_dom_is(docId, idsJson, String(s)); },
            has: function(s) {
                return makeSelection(docId, JSON.parse(__nt_dom_query(docId, idsJson, "has", String(s))));
            },
            first: function() { return makeSelection(docId, ids.length > 0 ? [ids[0]] : []); },
            last: function() { return makeSelection(docId, ids.length > 0 ? [ids[ids.length - 1]] : []); },
            eq: function(idx) {
                var i = idx < 0 ? ids.length + idx : idx;
                return makeSelection(docId, (i >= 0 && i < ids.length) ? [ids[i]] : []);
            },
            each: function(fn) {
                for (var i = 0; i < ids.length; i++) {
                    if (fn(i, makeSelection(docId, [ids[i]])) === false) break;
                }
                return sel;
            },
            map: function(fn) {
                var out = [];
                for (var i = 0; i < ids.length; i++) {
                    var val = fn(i, makeSelection(docId, [ids[i]]));
                    if (val !== undefined && val !== null) out.push(val);
                }
                return out;
            },
            text: function() { return __nt_dom_text(docId, idsJson); },
            html: function() { return __nt_dom_html(docId, idsJson); },
            attr: function(name) {
                var v = __nt_dom_attr(docId, idsJson, String(name));
                return v === null || v === undefined ? undefined : v;
            },
            attrs: function() { return JSON.parse(__nt_dom_attrs(docId, idsJson)); },
            data: function(name) {
                var all = JSON.parse(__nt_dom_attrs(docId, idsJson));
                if (name === undefined) {
                    var out = {};
                    var keys = Object.keys(all);
                    for (var i = 0; i < keys.length; i++) {
                        if (keys[i].indexOf("data-") === 0) out[keys[i]] = all[keys[i]];
                    }
                    return out;
                }
                var k = "data-" + String(name);
                return Object.prototype.hasOwnProperty.call(all, k) ? all[k] : undefined;
            }
        };
        return sel;
    }

    global.LoadDoc = function(html) {
        var docId = __nt_dom_load(String(html));
        var $ = function(selector) {
            if (selector && selector._docId !== undefined && Array.isArray(selector._ids)) {
                return selector;
            }
            if (!selector) {
                return makeSelection(docId, JSON.parse(__nt_dom_root(docId)));
            }
            return makeSelection(docId, JSON.parse(__nt_dom_find(docId, "[]", String(selector))));
        };
        return $;
    };

    global.Doc = function(html) {
        var docId = __nt_dom_load(String(html));
        var rootIds = JSON.parse(__nt_dom_root(docId));
        return makeSelection(docId, rootIds);
    };
})(globalThis);
"#;
