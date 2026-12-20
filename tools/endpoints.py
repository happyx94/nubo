#!/usr/bin/env python3
"""List API operations from the public OpenAPI schema and print a Rust
skeleton for a new endpoint group.

The schema lives at https://github.com/cloudflare/api-schemas (BSD-3-Clause).
Download openapi.json from there, then:

    tools/endpoints.py openapi.json '^/accounts/\\{account_id\\}/r2/buckets'
    tools/endpoints.py openapi.json '^/accounts/\\{account_id\\}/r2/buckets' --rust R2 > src/endpoints/r2.rs

The skeleton is a starting point: it has one method per operation with the
right HTTP method, path segments and query struct fields. Response types are
left as serde_json::Value; replace them with real structs, then add wiremock
tests next to the others in tests/.
"""

import argparse
import json
import re
import sys

METHODS = ("get", "post", "put", "patch", "delete")


def resolve(doc, obj):
    while isinstance(obj, dict) and "$ref" in obj:
        node = doc
        for part in obj["$ref"].lstrip("#/").split("/"):
            node = node[part]
        obj = node
    return obj


def snake(s):
    s = re.sub(r"[^0-9a-zA-Z]+", "_", s)
    s = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", s)
    return s.strip("_").lower()


def rust_type(schema):
    t = schema.get("type")
    if t == "boolean":
        return "bool"
    if t in ("integer", "number"):
        return "u64"
    return "String"


def method_name(method, path):
    """`list_buckets`, `get_buckets`, `create_buckets`, ... from the last literal segment."""
    tail = [p for p in path.split("/") if p and not p.startswith("{")][-1]
    if method == "get":
        verb = "get" if path.endswith("}") else "list"
    else:
        verb = {"post": "create", "put": "update", "patch": "patch", "delete": "delete"}[method]
    return snake(f"{verb}_{tail}")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("schema", help="path to openapi.json")
    ap.add_argument("pattern", help="regex matched against the path")
    ap.add_argument("--rust", metavar="TYPE", help="print a Rust module skeleton with this handle type name")
    args = ap.parse_args()

    doc = json.load(open(args.schema))
    rx = re.compile(args.pattern)
    ops = []
    for path in sorted(doc["paths"]):
        if not rx.search(path):
            continue
        item = doc["paths"][path]
        for m in METHODS:
            if m not in item:
                continue
            op = item[m]
            params = [resolve(doc, p) for p in item.get("parameters", []) + op.get("parameters", [])]
            ops.append((m, path, op, params))

    if not ops:
        sys.exit("no operations matched")

    if not args.rust:
        for m, path, op, params in ops:
            q = [p["name"] for p in params if p.get("in") == "query"]
            print(f"{m.upper():6} {path}  [{op.get('operationId', '')}] {op.get('summary', '')}")
            if q:
                print(f"       query: {', '.join(q)}")
        return

    out = [
        f"//! {args.rust}: generated skeleton, review before use.",
        "",
        "use reqwest::Method;",
        "use serde::Serialize;",
        "use serde_json::Value;",
        "",
        "use crate::client::Client;",
        "use crate::error::Result;",
        "",
    ]
    methods = []
    for m, path, op, params in ops:
        name = method_name(m, path)
        segs = [s for s in path.split("/") if s]
        args_ = [snake(s[1:-1]) for s in segs if s.startswith("{")]
        seg_exprs = [snake(s[1:-1]) if s.startswith("{") else f'"{s}"' for s in segs]
        query = [p for p in params if p.get("in") == "query"]
        qtype = None
        if query:
            qtype = "".join(w.capitalize() for w in name.split("_")) + "Params"
            out.append(f"/// Query options for `{name}`.")
            out.append("#[derive(Debug, Clone, Default, Serialize)]")
            out.append("#[non_exhaustive]")
            out.append(f"pub struct {qtype} {{")
            for p in query:
                field = snake(p["name"])
                if field in ("type", "match"):
                    field += "_"
                desc = (p.get("description") or p["name"]).strip().splitlines()[0]
                out.append(f"    /// {desc}")
                ren = f'rename = "{p["name"]}", ' if field != p["name"] else ""
                out.append(f'    #[serde({ren}skip_serializing_if = "Option::is_none")]')
                out.append(f"    pub {field}: Option<{rust_type(p.get('schema', {}))}>,")
            out.append("}")
            out.append("")
        sig = ["&self"] + [f"{a}: &str" for a in args_]
        if qtype:
            sig.append(f"params: &{qtype}")
        if m in ("post", "put", "patch"):
            sig.append("body: &Value")
        body = [f"        let rb = self.client.request(Method::{m.upper()}, &[{', '.join(seg_exprs)}]);"]
        if qtype:
            body.append("        let rb = rb.query(params);")
        if m in ("post", "put", "patch"):
            body.append("        let rb = rb.json(body);")
        body.append("        self.client.send_json(rb).await")
        methods.append(
            [f"    /// {op.get('summary', name)} (`{m.upper()} {path}`).",
             f"    pub async fn {name}({', '.join(sig)}) -> Result<Value> {{"]
            + body + ["    }"]
        )

    out += [
        "/// Handle for this endpoint group.",
        "#[derive(Debug, Clone, Copy)]",
        f"pub struct {args.rust}<'a> {{",
        "    client: &'a Client,",
        "}",
        "",
        f"impl<'a> {args.rust}<'a> {{",
        "    pub(crate) fn new(client: &'a Client) -> Self {",
        f"        {args.rust} {{ client }}",
        "    }",
    ]
    for mth in methods:
        out.append("")
        out += mth
    out.append("}")
    print("\n".join(out))


if __name__ == "__main__":
    main()
