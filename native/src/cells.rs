//! Code cells: model-written JavaScript runs in QuickJS with no ambient authority.
//!
//! The only way out of the sandbox is `__host(name, argsJson)`, which the runtime routes
//! through the effect gate. Everything a cell does not print or return stays inside it.

use rquickjs::{Context, Ctx, Exception, Function, Promise, Runtime, Value};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Host dispatcher: `(name, args_json) -> Ok(result_json) | Err(message)`.
pub type Host = Rc<dyn Fn(&str, &str) -> Result<String, String>>;

#[derive(Debug, Default, Clone)]
pub struct CellResult {
    /// JSON of the value the cell returned, if any.
    pub value: Option<String>,
    pub error: Option<String>,
    pub ms: u128,
}

const PRELUDE: &str = r#"
const __call = (name, args) => {
  const r = __host(name, JSON.stringify(args));
  return r === "" ? undefined : JSON.parse(r);
};
const __fmt = (x) => typeof x === "string" ? x : (x === undefined ? "undefined" : JSON.stringify(x, null, 2));
globalThis.print = (...a) => { __host("print", JSON.stringify([a.map(__fmt).join(" ")])); };
globalThis.console = { log: print, info: print, warn: print, error: print, debug: print };
// QuickJS has no Intl: grouping, fraction digits, percent and currency, the common cases.
Number.prototype.toLocaleString = function (_locale, o = {}) {
  const pct = o.style === "percent", cur = o.style === "currency";
  const min = o.minimumFractionDigits ?? (cur ? 2 : 0);
  const max = Math.max(min, o.maximumFractionDigits ?? (cur ? 2 : pct ? 0 : 3));
  let s = Math.abs(pct ? this * 100 : +this).toFixed(max);
  if (max > min) s = s.replace(new RegExp("(\\.\\d{" + min + "}\\d*?)0+$"), "$1").replace(/\.$/, "");
  const [i, f] = s.split(".");
  let out = i.replace(/\B(?=(\d{3})+(?!\d))/g, ",") + (f ? "." + f : "");
  if (cur) out = ({ USD: "$", EUR: "€", GBP: "£", JPY: "¥" }[o.currency ?? "USD"] ?? (o.currency + " ")) + out;
  if (pct) out += "%";
  return (this < 0 ? "-" : "") + out;
};
const __ns = (name, fns) => Object.freeze(Object.fromEntries(fns.map((f) => [f, (...a) => __call(name + "." + f, a)])));
globalThis.fs = __ns("fs", ["read", "write", "edit", "list", "find", "grep", "view", "share"]);
globalThis.web = __ns("web", ["search", "fetch", "request"]);
globalThis.secret = (...a) => __call("secret", a);
globalThis.memory = __ns("memory", ["search", "read", "save", "forget", "profile"]);
globalThis.skills = Object.freeze({ ...__ns("skills", ["search", "read", "list"]), run: async (name, args = {}) => { const src = await __call("skills.code", [name]); return await new (async () => {}).constructor("args", src)(args); } });
globalThis.mcp = __ns("mcp", ["servers", "tools", "call"]);
globalThis.routines = __ns("routines", ["list", "create", "update", "delete", "run", "preview"]);
globalThis.llm = (...a) => __call("llm", a);
globalThis.agent = __ns("agent", ["spawn", "all", "race", "ask", "list", "board"]);
globalThis.ui = __ns("ui", ["show"]);
globalThis.plan = __ns("plan", ["set", "add", "done", "get"]);
globalThis.history = __ns("history", ["search", "read"]);
globalThis.desktop = __ns("desktop", ["open", "snapshot", "screenshot", "act", "click", "type", "key", "scroll", "focus", "find", "read", "windows", "apps", "launch", "handoff", "trajectory", "replay", "run", "stop", "native"]);
globalThis.browser = __ns("browser", ["open", "snapshot", "act", "click", "type", "press", "select", "find", "extract", "screenshot", "tabs", "tab", "closeTab", "downloads", "close", "handoff", "trajectory", "replay", "run"]);
globalThis.sh = (...a) => __call("sh", a);
globalThis.py = (...a) => __call("py", a);
globalThis.expand = (...a) => __call("expand", a);
globalThis.help = (...a) => __call("help", a);
globalThis.store = (...a) => __call("store", a);
globalThis.load = (...a) => __call("load", a);
globalThis.use = (name) => new Proxy({}, { get: (_, f) => (...a) => __call(name + "." + String(f), a) });
"#;

fn describe_error(ctx: &Ctx<'_>, err: rquickjs::Error) -> String {
    if !matches!(err, rquickjs::Error::Exception) {
        return err.to_string();
    }
    let value = ctx.catch();
    if let Some(ex) = value.as_exception() {
        let msg = ex.message().unwrap_or_default();
        let stack = ex.stack().unwrap_or_default();
        // Keep the first frame only; deeper frames point into the prelude.
        let frame = stack
            .lines()
            .find(|l| l.contains("<cell>"))
            .unwrap_or("")
            .trim();
        return if frame.is_empty() {
            msg
        } else {
            format!("{msg} ({frame})")
        };
    }
    ctx.json_stringify(value)
        .ok()
        .flatten()
        .and_then(|s| s.to_string().ok())
        .unwrap_or_else(|| "uncaught exception".into())
}

/// Runs a cell. `paused` holds milliseconds spent waiting for you (approvals, undo windows),
/// which don't count against `timeout`.
pub fn run(code: &str, host: Host, timeout: Duration, paused: Arc<AtomicU64>) -> CellResult {
    let started = Instant::now();
    let p = paused.clone();
    let over =
        move || started.elapsed() >= timeout + Duration::from_millis(p.load(Ordering::SeqCst));
    let mut result = CellResult::default();
    let outcome = (|| -> Result<(), String> {
        let rt = Runtime::new().map_err(|e| e.to_string())?;
        rt.set_memory_limit(256 * 1024 * 1024);
        rt.set_max_stack_size(1024 * 1024);
        let over = over.clone();
        rt.set_interrupt_handler(Some(Box::new(over)));
        let ctx = Context::full(&rt).map_err(|e| e.to_string())?;
        ctx.with(|ctx| {
            let h = host.clone();
            let f = Function::new(
                ctx.clone(),
                move |ctx: Ctx<'_>, name: String, args: String| {
                    h(&name, &args).map_err(|e| Exception::throw_message(&ctx, &e))
                },
            )
            .map_err(|e| e.to_string())?;
            ctx.globals().set("__host", f).map_err(|e| e.to_string())?;
            ctx.eval::<(), _>(PRELUDE)
                .map_err(|e| describe_error(&ctx, e))?;
            let wrapped = format!("(async () => {{\n{code}\n}})()");
            let opts = {
                let mut o = rquickjs::context::EvalOptions::default();
                o.global = true;
                o.strict = false;
                o.filename = Some("<cell>".into());
                o
            };
            let promise: Promise = ctx
                .eval_with_options(wrapped, opts)
                .map_err(|e| describe_error(&ctx, e))?;
            let value: Value = match promise.finish() {
                Ok(v) => v,
                Err(rquickjs::Error::WouldBlock) => {
                    return Err("the cell awaited something that never finished".into());
                }
                Err(e) => return Err(describe_error(&ctx, e)),
            };
            if !value.is_undefined() {
                result.value = ctx
                    .json_stringify(value)
                    .ok()
                    .flatten()
                    .and_then(|s| s.to_string().ok());
            }
            Ok(())
        })
    })();
    if let Err(e) = outcome {
        result.error = Some(if over() {
            format!("cell stopped after {}s (time limit)", timeout.as_secs())
        } else {
            e
        });
    }
    result.ms = started.elapsed().as_millis();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn host(log: Rc<RefCell<Vec<String>>>) -> Host {
        Rc::new(move |name: &str, args: &str| {
            log.borrow_mut().push(format!("{name} {args}"));
            match name {
                "print" => Ok(String::new()),
                "fs.read" => Ok("\"file body\"".into()),
                "boom.x" => Err("denied by policy".into()),
                _ => Ok("null".into()),
            }
        })
    }

    #[test]
    fn runs_code_returns_value_and_routes_host_calls() {
        let log = Rc::new(RefCell::new(vec![]));
        let r = run(
            "const t = fs.read('a.txt'); print('len', t.length); return {n: t.length}",
            host(log.clone()),
            Duration::from_secs(5),
            Arc::default(),
        );
        assert_eq!(r.error, None);
        assert_eq!(r.value.as_deref(), Some("{\"n\":9}"));
        assert_eq!(log.borrow()[0], "fs.read [\"a.txt\"]");
        assert_eq!(log.borrow()[1], "print [\"len 9\"]");
    }

    #[test]
    fn numbers_format_without_intl() {
        let r = run(
            "return [(14986003.970000047).toLocaleString('en-US', {minimumFractionDigits: 2, maximumFractionDigits: 2}), (1234567).toLocaleString(), (-1234.5).toLocaleString(), (0.4213).toLocaleString('en', {style: 'percent'}), (99.5).toLocaleString('en', {style: 'currency', currency: 'EUR'}), (2.10).toLocaleString()]",
            host(Rc::default()),
            Duration::from_secs(5),
            Arc::default(),
        );
        assert_eq!(r.error, None);
        assert_eq!(
            r.value.as_deref(),
            Some(r#"["14,986,003.97","1,234,567","-1,234.5","42%","€99.50","2.1"]"#)
        );
    }

    #[test]
    fn host_errors_become_catchable_exceptions() {
        let log = Rc::new(RefCell::new(vec![]));
        let r = run(
            "try { use('boom').x() } catch (e) { return e.message }",
            host(log.clone()),
            Duration::from_secs(5),
            Arc::default(),
        );
        assert_eq!(r.value.as_deref(), Some("\"denied by policy\""));
        let r = run(
            "use('boom').x()",
            host(log),
            Duration::from_secs(5),
            Arc::default(),
        );
        assert!(r.error.unwrap().contains("denied by policy"));
    }

    #[test]
    fn await_works_and_infinite_loops_time_out() {
        let log = Rc::new(RefCell::new(vec![]));
        let r = run(
            "const x = await Promise.resolve(2); return x * 3",
            host(log.clone()),
            Duration::from_secs(5),
            Arc::default(),
        );
        assert_eq!(r.value.as_deref(), Some("6"));
        let r = run(
            "while (true) {}",
            host(log),
            Duration::from_millis(300),
            Arc::default(),
        );
        assert!(r.error.unwrap().contains("time limit"));
    }

    #[test]
    fn syntax_errors_are_reported() {
        let r = run(
            "return (",
            host(Rc::new(RefCell::new(vec![]))),
            Duration::from_secs(5),
            Arc::default(),
        );
        assert!(r.error.is_some());
    }
}
