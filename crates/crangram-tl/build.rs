//! Build-time Telegram TL schema parser and Rust code generator.

use std::{
    collections::{BTreeMap, BTreeSet},
    env,
    fmt::Write as _,
    fs,
    path::Path,
};

const SKIP_CTORS: &[&str] = &["vector", "boolFalse", "boolTrue"];
const MTPROTO_BINARY_STRING_FIELDS: &[&str] = &[
    "pq",
    "p",
    "q",
    "encrypted_answer",
    "encrypted_data",
    "dh_prime",
    "g_a",
    "g_b",
    "info",
];
const LARGE_VARIANT_FIELD_THRESHOLD: usize = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest_dir = env::var("CARGO_MANIFEST_DIR")?;
    let out_dir = env::var("OUT_DIR")?;
    let schemas_dir = Path::new(&manifest_dir).join("../../schemas");

    let mtproto_path = schemas_dir.join("mtproto.tl");
    let api_path = schemas_dir.join("api.tl");
    let secret_path = schemas_dir.join("end_to_end.md");

    emit_rerun(&mtproto_path);
    emit_rerun(&api_path);
    emit_rerun(&secret_path);

    let mtproto_src = fs::read_to_string(&mtproto_path)?;
    let api_src = fs::read_to_string(&api_path)?;
    let secret_md = fs::read_to_string(&secret_path)?;
    let secret_src = extract_tl_fence(&secret_md)?;

    let mtproto_schema = parse_tl_text(&mtproto_src, false, true)?;
    let api_schema = parse_tl_text(&api_src, false, false)?;
    let secret_schema = parse_tl_text(secret_src, true, false)?;

    if api_schema.layer.is_none() {
        return Err("schemas/api.tl is missing a `// LAYER N` directive".into());
    }

    let mtproto_code = generate_module("mtproto", &mtproto_schema, false)?;
    let api_code = generate_module("api", &api_schema, false)?;
    let secret_code = generate_module("secret", &secret_schema, true)?;

    let out = Path::new(&out_dir);
    fs::write(out.join("mtproto.rs"), mtproto_code)?;
    fs::write(out.join("api.rs"), api_code)?;
    fs::write(out.join("secret.rs"), secret_code)?;
    Ok(())
}

fn emit_rerun(path: &Path) {
    println!("cargo:rerun-if-changed={}", path.display());
}

fn extract_tl_fence(markdown: &str) -> Result<&str, String> {
    let after_open = markdown
        .split_once("```tl")
        .ok_or_else(|| "schemas/end_to_end.md has no ```tl fenced block".to_owned())?
        .1;
    let body = after_open
        .split_once("```")
        .ok_or_else(|| "schemas/end_to_end.md has an unterminated ```tl block".to_owned())?
        .0;
    Ok(body)
}

#[derive(Debug)]
struct Schema {
    layer: Option<i32>,
    ctors: Vec<Constructor>,
    funcs: Vec<Constructor>,
}

#[derive(Debug, Clone)]
struct Constructor {
    raw_name: String,
    ns: Option<String>,
    local_name: String,
    id: u32,
    params: Vec<Param>,
    ret: TlType,
    is_func: bool,
    layer: Option<i32>,
    type_params: Vec<String>,
}

#[derive(Debug, Clone)]
struct Param {
    name: String,
    kind: ParamKind,
}

#[derive(Debug, Clone)]
enum ParamKind {
    Flags,
    FlagTrue { flag: String, bit: u32 },
    FlagField { flag: String, bit: u32, ty: TlType },
    Field(TlType),
}

#[derive(Debug, Clone)]
enum TlType {
    Int,
    Long,
    Double,
    Str,
    Bytes,
    Int128,
    Int256,
    Bool,
    Vector { boxed_vec: bool, inner: Box<Self> },
    Named { raw: String, name: String },
    GenericParam(String),
}

fn parse_tl_text(
    text: &str,
    track_layers: bool,
    mtproto_binary_strings: bool,
) -> Result<Schema, String> {
    let mut layer = None;
    let mut current_layer = None;
    let mut is_func = false;
    let mut ctors = Vec::new();
    let mut funcs = Vec::new();

    for (line_no, raw_line) in text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(comment) = line.strip_prefix("//") {
            if let Some(rest) = comment.trim().strip_prefix("LAYER")
                && let Ok(parsed) = rest.trim().parse::<i32>()
            {
                layer = Some(parsed);
            }
            continue;
        }
        if line == "---functions---" {
            is_func = true;
            continue;
        }
        if line == "---types---" {
            is_func = false;
            continue;
        }
        if track_layers
            && let Some(inner) = line.strip_prefix("===").and_then(|s| s.strip_suffix("==="))
            && let Ok(parsed) = inner.trim().parse::<i32>()
        {
            current_layer = Some(parsed);
            continue;
        }
        let Some(ctor) = parse_constructor(line, is_func, current_layer, mtproto_binary_strings)
            .map_err(|err| format!("line {}: {err} (`{line}`)", line_no + 1))?
        else {
            continue;
        };
        if is_func {
            funcs.push(ctor);
        } else {
            ctors.push(ctor);
        }
    }

    Ok(Schema {
        layer,
        ctors,
        funcs,
    })
}

fn parse_constructor(
    line: &str,
    is_func: bool,
    layer: Option<i32>,
    mtproto_binary_strings: bool,
) -> Result<Option<Constructor>, String> {
    let stripped = line.trim_end_matches(';').trim();
    let Some((lhs, rhs)) = stripped.rsplit_once('=') else {
        return Ok(None);
    };
    let mut tokens = lhs.split_whitespace();
    let Some(head) = tokens.next() else {
        return Ok(None);
    };
    let Some((raw_name, hex_id)) = head.split_once('#') else {
        // Core pseudo-types and ID-less helper definitions (e.g. tlsClientHello) carry no wire ID.
        return Ok(None);
    };
    if hex_id.is_empty() || SKIP_CTORS.contains(&raw_name) {
        return Ok(None);
    }
    let id = u32::from_str_radix(hex_id, 16)
        .map_err(|err| format!("invalid hex constructor id `{hex_id}`: {err}"))?;

    let mut type_params = Vec::new();
    let mut params = Vec::new();
    for tok in tokens {
        if tok == "#" {
            continue;
        }
        if let Some(inner) = tok.strip_prefix('{').and_then(|s| s.strip_suffix('}')) {
            if let Some((tp_name, _kind)) = inner.split_once(':') {
                type_params.push(tp_name.to_owned());
            }
            continue;
        }
        let Some((name, raw_ty)) = tok.split_once(':') else {
            return Err(format!("malformed parameter token `{tok}`"));
        };
        let mut kind = parse_param_kind(raw_ty, &type_params)?;
        // Telegram's legacy mtproto.tl marks raw cryptographic byte buffers as `string`.
        if mtproto_binary_strings && MTPROTO_BINARY_STRING_FIELDS.contains(&name) {
            match &mut kind {
                ParamKind::Field(ty) | ParamKind::FlagField { ty, .. }
                    if matches!(ty, TlType::Str) =>
                {
                    *ty = TlType::Bytes;
                }
                _ => {}
            }
        }
        params.push(Param {
            name: name.to_owned(),
            kind,
        });
    }

    let ret = parse_type(rhs.trim(), &type_params)?;
    let (ns, local_name) = split_qualified(raw_name);
    Ok(Some(Constructor {
        raw_name: raw_name.to_owned(),
        ns,
        local_name,
        id,
        params,
        ret,
        is_func,
        layer,
        type_params,
    }))
}

fn parse_param_kind(raw_ty: &str, type_params: &[String]) -> Result<ParamKind, String> {
    if raw_ty == "#" {
        return Ok(ParamKind::Flags);
    }
    if let Some((cond, inner_ty)) = raw_ty.split_once('?') {
        let Some((flag, bit_str)) = cond.split_once('.') else {
            return Err(format!("invalid conditional flag `{cond}`"));
        };
        let bit = bit_str
            .parse::<u32>()
            .map_err(|err| format!("invalid flag bit `{bit_str}`: {err}"))?;
        if inner_ty == "true" {
            return Ok(ParamKind::FlagTrue {
                flag: flag.to_owned(),
                bit,
            });
        }
        let ty = parse_type(inner_ty, type_params)?;
        return Ok(ParamKind::FlagField {
            flag: flag.to_owned(),
            bit,
            ty,
        });
    }
    Ok(ParamKind::Field(parse_type(raw_ty, type_params)?))
}

fn parse_type(raw: &str, type_params: &[String]) -> Result<TlType, String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed
        .strip_prefix("Vector<")
        .and_then(|s| s.strip_suffix('>'))
    {
        return Ok(TlType::Vector {
            boxed_vec: true,
            inner: Box::new(parse_type(inner, type_params)?),
        });
    }
    if let Some(inner) = trimmed
        .strip_prefix("vector<")
        .and_then(|s| s.strip_suffix('>'))
    {
        return Ok(TlType::Vector {
            boxed_vec: false,
            inner: Box::new(parse_type(inner, type_params)?),
        });
    }
    let clean = trimmed.strip_prefix('!').unwrap_or(trimmed);
    if type_params.iter().any(|tp| tp == clean) {
        return Ok(TlType::GenericParam(clean.to_owned()));
    }
    match clean {
        "int" => Ok(TlType::Int),
        "long" => Ok(TlType::Long),
        "double" => Ok(TlType::Double),
        "string" => Ok(TlType::Str),
        "bytes" => Ok(TlType::Bytes),
        "int128" => Ok(TlType::Int128),
        "int256" => Ok(TlType::Int256),
        "Bool" => Ok(TlType::Bool),
        other => {
            let (_ns, name) = split_qualified(other);
            Ok(TlType::Named {
                raw: other.to_owned(),
                name,
            })
        }
    }
}

fn split_qualified(raw: &str) -> (Option<String>, String) {
    match raw.split_once('.') {
        Some((ns, name)) => (Some(ns.to_owned()), name.to_owned()),
        None => (None, raw.to_owned()),
    }
}

struct ResolvedSchema {
    ctors: Vec<CtorInfo>,
    funcs: Vec<CtorInfo>,
    enums: Vec<EnumInfo>,
    ctor_by_raw: BTreeMap<String, usize>,
    enum_by_raw: BTreeMap<String, usize>,
    single_ctor_by_raw: BTreeMap<String, usize>,
    boxed_edges: BTreeSet<(usize, usize)>,
    boxed_variants: BTreeSet<usize>,
}

struct EnumBuildResult {
    enums: Vec<EnumInfo>,
    enum_by_raw: BTreeMap<String, usize>,
    single_ctor_by_raw: BTreeMap<String, usize>,
}

struct CtorInfo {
    ctor: Constructor,
    struct_name: String,
    mod_name: Option<String>,
    rust_path: String,
}

struct EnumInfo {
    enum_name: String,
    mod_name: Option<String>,
    rust_path: String,
    variants: Vec<VariantInfo>,
}

struct VariantInfo {
    name: String,
    ctor_idx: usize,
}

fn resolve_schema(
    module_name: &str,
    schema: &Schema,
    disambiguate_layers: bool,
) -> Result<ResolvedSchema, String> {
    let mut name_counts: BTreeMap<&str, usize> = BTreeMap::new();
    for ctor in &schema.ctors {
        *name_counts.entry(ctor.raw_name.as_str()).or_insert(0) += 1;
    }

    let mut ctors = Vec::with_capacity(schema.ctors.len());
    let mut ctor_by_raw = BTreeMap::new();
    let mut seen_structs: BTreeSet<(Option<String>, String)> = BTreeSet::new();
    let mut by_ret: BTreeMap<String, Vec<usize>> = BTreeMap::new();

    for (idx, ctor) in schema.ctors.iter().enumerate() {
        let mut struct_name = to_upper_camel(&ctor.local_name);
        if disambiguate_layers
            && name_counts
                .get(ctor.raw_name.as_str())
                .copied()
                .unwrap_or(0)
                > 1
            && let Some(ly) = ctor.layer
        {
            let _ = write!(struct_name, "V{ly}");
        }
        struct_name = escape_type_ident(&struct_name);
        let mod_name = ctor.ns.as_deref().map(escape_mod_ident);
        if !seen_structs.insert((mod_name.clone(), struct_name.clone())) {
            return Err(format!(
                "{module_name}: duplicate type struct `{struct_name}` in namespace `{mod_name:?}`"
            ));
        }
        let rust_path = format_item_path(module_name, "types", mod_name.as_deref(), &struct_name);
        if let TlType::Named { ref raw, .. } = ctor.ret {
            by_ret.entry(raw.clone()).or_default().push(idx);
        }
        ctor_by_raw.entry(ctor.raw_name.clone()).or_insert(idx);
        ctors.push(CtorInfo {
            ctor: ctor.clone(),
            struct_name,
            mod_name,
            rust_path,
        });
    }

    let EnumBuildResult {
        enums,
        enum_by_raw,
        single_ctor_by_raw,
    } = build_enums(
        module_name,
        &ctors,
        by_ret,
        disambiguate_layers,
        &name_counts,
    )?;

    let mut funcs = Vec::with_capacity(schema.funcs.len());
    let mut seen_funcs: BTreeSet<(Option<String>, String)> = BTreeSet::new();
    for ctor in &schema.funcs {
        let struct_name = escape_type_ident(&to_upper_camel(&ctor.local_name));
        let mod_name = ctor.ns.as_deref().map(escape_mod_ident);
        if !seen_funcs.insert((mod_name.clone(), struct_name.clone())) {
            return Err(format!(
                "{module_name}: duplicate function struct `{struct_name}` in namespace `{mod_name:?}`"
            ));
        }
        let rust_path =
            format_item_path(module_name, "functions", mod_name.as_deref(), &struct_name);
        funcs.push(CtorInfo {
            ctor: ctor.clone(),
            struct_name,
            mod_name,
            rust_path,
        });
    }

    let (boxed_edges, boxed_variants) = compute_boxing(
        &ctors,
        &enums,
        &ctor_by_raw,
        &enum_by_raw,
        &single_ctor_by_raw,
    );

    Ok(ResolvedSchema {
        ctors,
        funcs,
        enums,
        ctor_by_raw,
        enum_by_raw,
        single_ctor_by_raw,
        boxed_edges,
        boxed_variants,
    })
}

fn build_enums(
    module_name: &str,
    ctors: &[CtorInfo],
    by_ret: BTreeMap<String, Vec<usize>>,
    disambiguate_layers: bool,
    name_counts: &BTreeMap<&str, usize>,
) -> Result<EnumBuildResult, String> {
    let mut enums = Vec::new();
    let mut enum_by_raw = BTreeMap::new();
    let mut single_ctor_by_raw = BTreeMap::new();
    let mut seen_enums: BTreeSet<(Option<String>, String)> = BTreeSet::new();

    for (raw_ret, idxs) in by_ret {
        if idxs.len() == 1 {
            single_ctor_by_raw.insert(raw_ret, idxs[0]);
            continue;
        }
        let (ns, local) = split_qualified(&raw_ret);
        let enum_name = escape_type_ident(&to_upper_camel(&local));
        let mod_name = ns.as_deref().map(escape_mod_ident);
        if !seen_enums.insert((mod_name.clone(), enum_name.clone())) {
            return Err(format!(
                "{module_name}: duplicate enum `{enum_name}` in namespace `{mod_name:?}`"
            ));
        }
        let mut variants = Vec::with_capacity(idxs.len());
        let mut seen_variants = BTreeSet::new();
        for idx in idxs {
            let info = &ctors[idx];
            let mut vname = strip_enum_prefix(&info.struct_name, &enum_name);
            if disambiguate_layers
                && name_counts
                    .get(info.ctor.raw_name.as_str())
                    .copied()
                    .unwrap_or(0)
                    > 1
                && vname == enum_name
                && let Some(ly) = info.ctor.layer
            {
                vname = format!("V{ly}");
            }
            vname = escape_type_ident(&vname);
            if !seen_variants.insert(vname.clone()) {
                vname = escape_type_ident(&info.struct_name);
                if !seen_variants.insert(vname.clone()) {
                    vname = format!("{vname}_{:08x}", info.ctor.id);
                    seen_variants.insert(vname.clone());
                }
            }
            variants.push(VariantInfo {
                name: vname,
                ctor_idx: idx,
            });
        }
        let rust_path = format_item_path(module_name, "enums", mod_name.as_deref(), &enum_name);
        let enum_idx = enums.len();
        enum_by_raw.insert(raw_ret, enum_idx);
        enums.push(EnumInfo {
            enum_name,
            mod_name,
            rust_path,
            variants,
        });
    }

    Ok(EnumBuildResult {
        enums,
        enum_by_raw,
        single_ctor_by_raw,
    })
}

fn strip_enum_prefix(struct_name: &str, enum_name: &str) -> String {
    let s_bytes = struct_name.as_bytes();
    let e_bytes = enum_name.as_bytes();
    if s_bytes.len() > e_bytes.len() && s_bytes[..e_bytes.len()].eq_ignore_ascii_case(e_bytes) {
        let rest = &struct_name[e_bytes.len()..];
        if !rest.is_empty() && !rest.as_bytes()[0].is_ascii_digit() {
            return rest.to_owned();
        }
    }
    struct_name.to_owned()
}

fn compute_boxing(
    ctors: &[CtorInfo],
    enums: &[EnumInfo],
    ctor_by_raw: &BTreeMap<String, usize>,
    enum_by_raw: &BTreeMap<String, usize>,
    single_ctor_by_raw: &BTreeMap<String, usize>,
) -> (BTreeSet<(usize, usize)>, BTreeSet<usize>) {
    let enum_offset = ctors.len();
    let total_nodes = ctors.len() + enums.len();
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); total_nodes];

    for (c_idx, info) in ctors.iter().enumerate() {
        for param in &info.ctor.params {
            let Some(ty) = direct_param_type(&param.kind) else {
                continue;
            };
            if let Some(target) = resolve_graph_node(
                ty,
                enum_offset,
                ctor_by_raw,
                enum_by_raw,
                single_ctor_by_raw,
            ) {
                adj[c_idx].push(target);
            }
        }
    }
    for (e_idx, einfo) in enums.iter().enumerate() {
        let u = enum_offset + e_idx;
        for var in &einfo.variants {
            adj[u].push(var.ctor_idx);
        }
    }

    let sccs = tarjan_scc(&adj);
    let mut boxed_edges = BTreeSet::new();
    for (c_idx, info) in ctors.iter().enumerate() {
        for (p_idx, param) in info.ctor.params.iter().enumerate() {
            let Some(ty) = direct_param_type(&param.kind) else {
                continue;
            };
            if let Some(target) = resolve_graph_node(
                ty,
                enum_offset,
                ctor_by_raw,
                enum_by_raw,
                single_ctor_by_raw,
            ) && sccs[c_idx] == sccs[target]
            {
                boxed_edges.insert((c_idx, p_idx));
            }
        }
    }

    let mut boxed_variants = BTreeSet::new();
    for (e_idx, einfo) in enums.iter().enumerate() {
        let u = enum_offset + e_idx;
        for var in &einfo.variants {
            let c_idx = var.ctor_idx;
            let field_count = ctors[c_idx]
                .ctor
                .params
                .iter()
                .filter(|p| matches!(p.kind, ParamKind::Field(_) | ParamKind::FlagField { .. }))
                .count();
            if sccs[u] == sccs[c_idx] || field_count >= LARGE_VARIANT_FIELD_THRESHOLD {
                boxed_variants.insert(c_idx);
            }
        }
    }

    (boxed_edges, boxed_variants)
}

fn direct_param_type(kind: &ParamKind) -> Option<&TlType> {
    match kind {
        ParamKind::Field(ty) | ParamKind::FlagField { ty, .. } => Some(ty),
        ParamKind::Flags | ParamKind::FlagTrue { .. } => None,
    }
}

fn resolve_graph_node(
    ty: &TlType,
    enum_offset: usize,
    ctor_by_raw: &BTreeMap<String, usize>,
    enum_by_raw: &BTreeMap<String, usize>,
    single_ctor_by_raw: &BTreeMap<String, usize>,
) -> Option<usize> {
    match ty {
        TlType::Named { raw, .. } => {
            if let Some(&e_idx) = enum_by_raw.get(raw) {
                Some(enum_offset + e_idx)
            } else if let Some(&c_idx) = single_ctor_by_raw.get(raw) {
                Some(c_idx)
            } else {
                ctor_by_raw.get(raw).copied()
            }
        }
        _ => None,
    }
}

fn tarjan_scc(adj: &[Vec<usize>]) -> Vec<usize> {
    struct Tarjan<'a> {
        adj: &'a [Vec<usize>],
        index: usize,
        scc_count: usize,
        indices: Vec<Option<usize>>,
        lowlink: Vec<usize>,
        on_stack: Vec<bool>,
        stack: Vec<usize>,
        scc_id: Vec<usize>,
    }

    impl Tarjan<'_> {
        fn strongconnect(&mut self, v: usize) {
            let my_idx = self.index;
            self.index += 1;
            self.indices[v] = Some(my_idx);
            self.lowlink[v] = my_idx;
            self.stack.push(v);
            self.on_stack[v] = true;

            for &w in &self.adj[v] {
                if self.indices[w].is_none() {
                    self.strongconnect(w);
                    self.lowlink[v] = self.lowlink[v].min(self.lowlink[w]);
                } else if self.on_stack[w]
                    && let Some(w_idx) = self.indices[w]
                {
                    self.lowlink[v] = self.lowlink[v].min(w_idx);
                }
            }

            if self.lowlink[v] == my_idx {
                let id = self.scc_count;
                self.scc_count += 1;
                while let Some(w) = self.stack.pop() {
                    self.on_stack[w] = false;
                    self.scc_id[w] = id;
                    if w == v {
                        break;
                    }
                }
            }
        }
    }

    let n = adj.len();
    let mut state = Tarjan {
        adj,
        index: 0,
        scc_count: 0,
        indices: vec![None; n],
        lowlink: vec![0; n],
        on_stack: vec![false; n],
        stack: Vec::new(),
        scc_id: vec![0; n],
    };
    for v in 0..n {
        if state.indices[v].is_none() {
            state.strongconnect(v);
        }
    }
    state.scc_id
}

fn generate_module(
    module_name: &str,
    schema: &Schema,
    disambiguate_layers: bool,
) -> Result<String, String> {
    let resolved = resolve_schema(module_name, schema, disambiguate_layers)?;
    let mut out = String::with_capacity(64 * 1024);

    if let Some(layer) = schema.layer {
        let _ = writeln!(
            out,
            "/// Telegram API schema layer parsed from `schemas/api.tl`."
        );
        let _ = writeln!(out, "pub const API_LAYER: i32 = {layer};\n");
    }

    write_types_mod(&mut out, &resolved);
    write_enums_mod(&mut out, &resolved);
    if !resolved.funcs.is_empty() {
        write_funcs_mod(&mut out, &resolved);
    }

    Ok(out)
}

fn write_types_mod(out: &mut String, resolved: &ResolvedSchema) {
    let mut groups: BTreeMap<Option<String>, Vec<usize>> = BTreeMap::new();
    for (idx, info) in resolved.ctors.iter().enumerate() {
        groups.entry(info.mod_name.clone()).or_default().push(idx);
    }
    let _ = writeln!(out, "pub mod types {{");
    for (mod_name, idxs) in groups {
        if let Some(ref ns) = mod_name {
            let _ = writeln!(out, "pub mod {ns} {{");
        }
        for idx in idxs {
            write_struct(out, resolved, &resolved.ctors[idx], Some(idx));
        }
        if mod_name.is_some() {
            let _ = writeln!(out, "}}");
        }
    }
    let _ = writeln!(out, "}}\n");
}

fn write_enums_mod(out: &mut String, resolved: &ResolvedSchema) {
    let mut groups: BTreeMap<Option<String>, Vec<&EnumInfo>> = BTreeMap::new();
    for einfo in &resolved.enums {
        groups
            .entry(einfo.mod_name.clone())
            .or_default()
            .push(einfo);
    }
    let _ = writeln!(out, "pub mod enums {{");
    for (mod_name, list) in groups {
        if let Some(ref ns) = mod_name {
            let _ = writeln!(out, "pub mod {ns} {{");
        }
        for einfo in list {
            write_enum(out, resolved, einfo);
        }
        if mod_name.is_some() {
            let _ = writeln!(out, "}}");
        }
    }
    let _ = writeln!(out, "}}\n");
}

fn write_funcs_mod(out: &mut String, resolved: &ResolvedSchema) {
    let mut groups: BTreeMap<Option<String>, Vec<&CtorInfo>> = BTreeMap::new();
    for info in &resolved.funcs {
        groups.entry(info.mod_name.clone()).or_default().push(info);
    }
    let _ = writeln!(out, "pub mod functions {{");
    for (mod_name, list) in groups {
        if let Some(ref ns) = mod_name {
            let _ = writeln!(out, "pub mod {ns} {{");
        }
        for info in list {
            write_struct(out, resolved, info, None);
        }
        if mod_name.is_some() {
            let _ = writeln!(out, "}}");
        }
    }
    let _ = writeln!(out, "}}\n");
}

fn write_struct(
    out: &mut String,
    resolved: &ResolvedSchema,
    info: &CtorInfo,
    ctor_idx: Option<usize>,
) {
    let ctor = &info.ctor;
    let name = &info.struct_name;
    let has_generic = !ctor.type_params.is_empty();
    let generics_decl = format_generics(&ctor.type_params, "");
    let ser_generics = format_generics(&ctor.type_params, ": crate::wire::TlSerialize");
    let de_generics = format_generics(&ctor.type_params, ": crate::wire::TlDeserialize");
    let fn_generics = format_generics(&ctor.type_params, ": crate::wire::TlFunction");
    let generics_args = format_generics(&ctor.type_params, "");

    let data_params: Vec<(usize, &Param)> = ctor
        .params
        .iter()
        .enumerate()
        .filter(|(_, p)| !matches!(p.kind, ParamKind::Flags))
        .collect();

    if data_params.is_empty() && !has_generic {
        let _ = writeln!(out, "#[derive(Debug, Clone, Copy, PartialEq, Eq)]");
        let _ = writeln!(out, "pub struct {name};");
    } else {
        let _ = writeln!(out, "#[derive(Debug, Clone, PartialEq)]");
        let _ = writeln!(out, "pub struct {name}{generics_decl} {{");
        for &(p_idx, param) in &data_params {
            let field_name = escape_field_ident(&to_snake_case(&param.name));
            let is_boxed = ctor_idx.is_some_and(|ci| resolved.boxed_edges.contains(&(ci, p_idx)));
            let ty_str = param_rust_type(resolved, &param.kind, is_boxed);
            let _ = writeln!(out, "    pub {field_name}: {ty_str},");
        }
        let _ = writeln!(out, "}}");
    }

    let _ = writeln!(out, "impl{generics_decl} {name}{generics_args} {{");
    let _ = writeln!(
        out,
        "    pub const CONSTRUCTOR_ID: u32 = 0x{:08x};",
        ctor.id
    );
    let _ = writeln!(out, "}}");

    let _ = writeln!(
        out,
        "impl{ser_generics} crate::wire::TlSerialize for {name}{generics_args} {{"
    );
    let _ = writeln!(
        out,
        "    fn constructor_id(&self) -> u32 {{ 0x{:08x} }}",
        ctor.id
    );
    let _ = writeln!(
        out,
        "    fn serialize_bare(&self, w: &mut crate::wire::TlWriter) {{"
    );
    write_serialize_body(out, resolved, ctor, ctor_idx);
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    let _ = writeln!(
        out,
        "impl{de_generics} crate::wire::TlDeserialize for {name}{generics_args} {{"
    );
    let _ = writeln!(
        out,
        "    fn deserialize_boxed(r: &mut crate::wire::TlReader<'_>) -> ::core::result::Result<Self, crate::wire::TlError> {{"
    );
    let _ = writeln!(out, "        let ctor = r.read_u32()?;");
    let _ = writeln!(
        out,
        "        <Self as crate::wire::TlBareDeserialize>::deserialize_bare(r, ctor)"
    );
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    let _ = writeln!(
        out,
        "impl{de_generics} crate::wire::TlBareDeserialize for {name}{generics_args} {{"
    );
    let _ = writeln!(
        out,
        "    fn deserialize_bare(r: &mut crate::wire::TlReader<'_>, ctor_id: u32) -> ::core::result::Result<Self, crate::wire::TlError> {{"
    );
    let _ = writeln!(out, "        if ctor_id != 0x{:08x} {{", ctor.id);
    let _ = writeln!(
        out,
        "            return ::core::result::Result::Err(crate::wire::TlError::InvalidConstructor(ctor_id));"
    );
    let _ = writeln!(out, "        }}");
    if data_params.is_empty() && !has_generic {
        let _ = writeln!(out, "        ::core::result::Result::Ok(Self)");
    } else {
        write_deserialize_body(out, resolved, ctor, ctor_idx);
    }
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    if ctor.is_func {
        let ret_ty = match &ctor.ret {
            TlType::GenericParam(tp) => format!("{tp}::Return"),
            other => rust_type(resolved, other, false),
        };
        let _ = writeln!(
            out,
            "impl{fn_generics} crate::wire::TlFunction for {name}{generics_args} {{"
        );
        let _ = writeln!(out, "    type Return = {ret_ty};");
        let _ = writeln!(out, "    const CONSTRUCTOR_ID: u32 = 0x{:08x};", ctor.id);
        let _ = writeln!(out, "}}");
    }
}

fn write_serialize_body(
    out: &mut String,
    resolved: &ResolvedSchema,
    ctor: &Constructor,
    ctor_idx: Option<usize>,
) {
    let flag_words: Vec<&str> = ctor
        .params
        .iter()
        .filter_map(|p| matches!(p.kind, ParamKind::Flags).then_some(p.name.as_str()))
        .collect();

    for fw in &flag_words {
        let fw_var = escape_field_ident(&to_snake_case(fw));
        let _ = writeln!(out, "        let mut {fw_var}: u32 = 0;");
        for param in &ctor.params {
            let field = escape_field_ident(&to_snake_case(&param.name));
            match &param.kind {
                ParamKind::FlagTrue { flag, bit } if flag == fw => {
                    let _ = writeln!(
                        out,
                        "        if self.{field} {{ {fw_var} |= 1u32 << {bit}; }}"
                    );
                }
                ParamKind::FlagField { flag, bit, .. } if flag == fw => {
                    let _ = writeln!(
                        out,
                        "        if self.{field}.is_some() {{ {fw_var} |= 1u32 << {bit}; }}"
                    );
                }
                _ => {}
            }
        }
    }

    for (p_idx, param) in ctor.params.iter().enumerate() {
        let field = escape_field_ident(&to_snake_case(&param.name));
        let is_boxed = ctor_idx.is_some_and(|ci| resolved.boxed_edges.contains(&(ci, p_idx)));
        match &param.kind {
            ParamKind::Flags => {
                let _ = writeln!(out, "        w.write_u32({field});");
            }
            ParamKind::FlagTrue { .. } => {}
            ParamKind::FlagField { ty, .. } => {
                let expr = write_value_expr(resolved, ty, "val", is_boxed, false);
                let _ = writeln!(
                    out,
                    "        if let ::core::option::Option::Some(ref val) = self.{field} {{ {expr}; }}"
                );
            }
            ParamKind::Field(ty) => {
                let expr = write_value_expr(resolved, ty, &format!("self.{field}"), is_boxed, true);
                let _ = writeln!(out, "        {expr};");
            }
        }
    }
}

fn write_value_expr(
    resolved: &ResolvedSchema,
    ty: &TlType,
    expr: &str,
    is_boxed_field: bool,
    by_value: bool,
) -> String {
    let ref_expr = if by_value {
        format!("&{expr}")
    } else {
        expr.to_owned()
    };
    let val_expr = if by_value {
        expr.to_owned()
    } else {
        format!("*{expr}")
    };
    match ty {
        TlType::Int => format!("w.write_i32({val_expr})"),
        TlType::Long => format!("w.write_i64({val_expr})"),
        TlType::Double => format!("w.write_f64({val_expr})"),
        TlType::Str => format!("w.write_str({ref_expr})"),
        TlType::Bytes => format!("w.write_bytes({ref_expr})"),
        TlType::Int128 => format!("w.write_int128({val_expr})"),
        TlType::Int256 => format!("w.write_int256({val_expr})"),
        TlType::Bool => format!("w.write_bool({val_expr})"),
        TlType::Vector { boxed_vec, inner } => {
            if matches!(inner.as_ref(), TlType::Bytes) {
                if *boxed_vec {
                    format!("w.write_bytes_vector({ref_expr})")
                } else {
                    format!("w.write_bare_bytes_vector({ref_expr})")
                }
            } else if *boxed_vec {
                format!("w.write_vector({ref_expr})")
            } else if is_bare_ctor_ref(resolved, inner) {
                format!("w.write_bare_vector_items({ref_expr})")
            } else {
                format!("w.write_bare_vector({ref_expr})")
            }
        }
        TlType::Named { .. } | TlType::GenericParam(_) => {
            let target = if is_boxed_field {
                format!("{expr}.as_ref()")
            } else {
                ref_expr
            };
            format!("crate::wire::TlSerialize::serialize_boxed({target}, w)")
        }
    }
}

fn write_deserialize_body(
    out: &mut String,
    resolved: &ResolvedSchema,
    ctor: &Constructor,
    ctor_idx: Option<usize>,
) {
    let _ = writeln!(out, "        r.with_nesting(|r| {{");
    for (p_idx, param) in ctor.params.iter().enumerate() {
        let field = escape_field_ident(&to_snake_case(&param.name));
        let is_boxed = ctor_idx.is_some_and(|ci| resolved.boxed_edges.contains(&(ci, p_idx)));
        match &param.kind {
            ParamKind::Flags => {
                let _ = writeln!(out, "            let {field} = r.read_u32()?;");
            }
            ParamKind::FlagTrue { flag, bit } => {
                let flag_var = escape_field_ident(&to_snake_case(flag));
                let _ = writeln!(
                    out,
                    "            let {field} = ({flag_var} & (1u32 << {bit})) != 0;"
                );
            }
            ParamKind::FlagField { flag, bit, ty } => {
                let flag_var = escape_field_ident(&to_snake_case(flag));
                let read_expr = read_value_expr(resolved, ty, is_boxed);
                let _ = writeln!(
                    out,
                    "            let {field} = if ({flag_var} & (1u32 << {bit})) != 0 {{ ::core::option::Option::Some({read_expr}) }} else {{ ::core::option::Option::None }};"
                );
            }
            ParamKind::Field(ty) => {
                let read_expr = read_value_expr(resolved, ty, is_boxed);
                let _ = writeln!(out, "            let {field} = {read_expr};");
            }
        }
    }
    let _ = writeln!(out, "            ::core::result::Result::Ok(Self {{");
    for param in &ctor.params {
        if matches!(param.kind, ParamKind::Flags) {
            continue;
        }
        let field = escape_field_ident(&to_snake_case(&param.name));
        let _ = writeln!(out, "                {field},");
    }
    let _ = writeln!(out, "            }})");
    let _ = writeln!(out, "        }})");
}

fn read_value_expr(resolved: &ResolvedSchema, ty: &TlType, is_boxed_field: bool) -> String {
    match ty {
        TlType::Int => "r.read_i32()?".to_owned(),
        TlType::Long => "r.read_i64()?".to_owned(),
        TlType::Double => "r.read_f64()?".to_owned(),
        TlType::Str => "r.read_str()?".to_owned(),
        TlType::Bytes => "r.read_bytes()?".to_owned(),
        TlType::Int128 => "r.read_int128()?".to_owned(),
        TlType::Int256 => "r.read_int256()?".to_owned(),
        TlType::Bool => "r.read_bool()?".to_owned(),
        TlType::Vector { boxed_vec, inner } => {
            if matches!(inner.as_ref(), TlType::Bytes) {
                if *boxed_vec {
                    "r.read_bytes_vector()?".to_owned()
                } else {
                    "r.read_bare_bytes_vector()?".to_owned()
                }
            } else if *boxed_vec {
                "r.read_vector()?".to_owned()
            } else if is_bare_ctor_ref(resolved, inner) {
                let inner_ty = rust_type(resolved, inner, false);
                format!("r.read_bare_vector_items::<{inner_ty}>({inner_ty}::CONSTRUCTOR_ID)?")
            } else {
                "r.read_bare_vector()?".to_owned()
            }
        }
        TlType::Named { .. } | TlType::GenericParam(_) => {
            let ty_str = rust_type(resolved, ty, false);
            let expr = format!("<{ty_str} as crate::wire::TlDeserialize>::deserialize_boxed(r)?");
            if is_boxed_field {
                format!("::std::boxed::Box::new({expr})")
            } else {
                expr
            }
        }
    }
}

fn write_enum(out: &mut String, resolved: &ResolvedSchema, einfo: &EnumInfo) {
    let name = &einfo.enum_name;
    let _ = writeln!(out, "#[derive(Debug, Clone, PartialEq)]");
    let _ = writeln!(out, "pub enum {name} {{");
    for var in &einfo.variants {
        let target = &resolved.ctors[var.ctor_idx].rust_path;
        let payload = if resolved.boxed_variants.contains(&var.ctor_idx) {
            format!("::std::boxed::Box<{target}>")
        } else {
            target.clone()
        };
        let _ = writeln!(out, "    {}({payload}),", var.name);
    }
    let _ = writeln!(out, "}}");

    let _ = writeln!(out, "impl crate::wire::TlSerialize for {name} {{");
    let _ = writeln!(out, "    fn constructor_id(&self) -> u32 {{");
    let _ = writeln!(out, "        match self {{");
    for var in &einfo.variants {
        let ctor_id = resolved.ctors[var.ctor_idx].ctor.id;
        let _ = writeln!(out, "            Self::{}(_) => 0x{ctor_id:08x},", var.name);
    }
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(
        out,
        "    fn serialize_bare(&self, w: &mut crate::wire::TlWriter) {{"
    );
    let _ = writeln!(out, "        match self {{");
    for var in &einfo.variants {
        let inner = if resolved.boxed_variants.contains(&var.ctor_idx) {
            "v.as_ref()"
        } else {
            "v"
        };
        let _ = writeln!(
            out,
            "            Self::{}(v) => crate::wire::TlSerialize::serialize_bare({inner}, w),",
            var.name
        );
    }
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    let _ = writeln!(out, "impl crate::wire::TlDeserialize for {name} {{");
    let _ = writeln!(
        out,
        "    fn deserialize_boxed(r: &mut crate::wire::TlReader<'_>) -> ::core::result::Result<Self, crate::wire::TlError> {{"
    );
    let _ = writeln!(out, "        let ctor = r.read_u32()?;");
    let _ = writeln!(
        out,
        "        <Self as crate::wire::TlBareDeserialize>::deserialize_bare(r, ctor)"
    );
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    let _ = writeln!(out, "impl crate::wire::TlBareDeserialize for {name} {{");
    let _ = writeln!(
        out,
        "    fn deserialize_bare(r: &mut crate::wire::TlReader<'_>, ctor_id: u32) -> ::core::result::Result<Self, crate::wire::TlError> {{"
    );
    let _ = writeln!(out, "        match ctor_id {{");
    for var in &einfo.variants {
        let target = &resolved.ctors[var.ctor_idx].rust_path;
        let ctor_id = resolved.ctors[var.ctor_idx].ctor.id;
        let decode =
            format!("<{target} as crate::wire::TlBareDeserialize>::deserialize_bare(r, ctor_id)?");
        let wrapped = if resolved.boxed_variants.contains(&var.ctor_idx) {
            format!("::std::boxed::Box::new({decode})")
        } else {
            decode
        };
        let _ = writeln!(
            out,
            "            0x{ctor_id:08x} => ::core::result::Result::Ok(Self::{}({wrapped})),",
            var.name
        );
    }
    let _ = writeln!(
        out,
        "            other => ::core::result::Result::Err(crate::wire::TlError::InvalidConstructor(other)),"
    );
    let _ = writeln!(out, "        }}");
    let _ = writeln!(out, "    }}");
    let _ = writeln!(out, "}}");

    for var in &einfo.variants {
        let target = &resolved.ctors[var.ctor_idx].rust_path;
        let _ = writeln!(out, "impl ::core::convert::From<{target}> for {name} {{");
        let _ = writeln!(out, "    fn from(value: {target}) -> Self {{");
        if resolved.boxed_variants.contains(&var.ctor_idx) {
            let _ = writeln!(
                out,
                "        Self::{}(::std::boxed::Box::new(value))",
                var.name
            );
        } else {
            let _ = writeln!(out, "        Self::{}(value)", var.name);
        }
        let _ = writeln!(out, "    }}");
        let _ = writeln!(out, "}}");
    }
}

fn param_rust_type(resolved: &ResolvedSchema, kind: &ParamKind, is_boxed: bool) -> String {
    match kind {
        ParamKind::Flags => unreachable!("flags word is synthesized and has no struct field"),
        ParamKind::FlagTrue { .. } => "bool".to_owned(),
        ParamKind::FlagField { ty, .. } => {
            format!(
                "::core::option::Option<{}>",
                rust_type(resolved, ty, is_boxed)
            )
        }
        ParamKind::Field(ty) => rust_type(resolved, ty, is_boxed),
    }
}

fn rust_type(resolved: &ResolvedSchema, ty: &TlType, is_boxed: bool) -> String {
    let base = match ty {
        TlType::Int => "i32".to_owned(),
        TlType::Long => "i64".to_owned(),
        TlType::Double => "f64".to_owned(),
        TlType::Str => "::std::string::String".to_owned(),
        TlType::Bytes => "::std::vec::Vec<u8>".to_owned(),
        TlType::Int128 => "[u8; 16]".to_owned(),
        TlType::Int256 => "[u8; 32]".to_owned(),
        TlType::Bool => "bool".to_owned(),
        TlType::Vector { inner, .. } => {
            format!("::std::vec::Vec<{}>", rust_type(resolved, inner, false))
        }
        TlType::Named { raw, .. } => {
            if let Some(&e_idx) = resolved.enum_by_raw.get(raw) {
                resolved.enums[e_idx].rust_path.clone()
            } else if let Some(&c_idx) = resolved.single_ctor_by_raw.get(raw) {
                resolved.ctors[c_idx].rust_path.clone()
            } else if let Some(&c_idx) = resolved.ctor_by_raw.get(raw) {
                resolved.ctors[c_idx].rust_path.clone()
            } else {
                format!("UNKNOWN_TYPE_{raw}")
            }
        }
        TlType::GenericParam(tp) => tp.clone(),
    };
    if is_boxed {
        format!("::std::boxed::Box<{base}>")
    } else {
        base
    }
}

fn is_bare_ctor_ref(resolved: &ResolvedSchema, ty: &TlType) -> bool {
    match ty {
        TlType::Named { raw, name, .. } => {
            name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && !resolved.enum_by_raw.contains_key(raw)
                && !resolved.single_ctor_by_raw.contains_key(raw)
                && resolved.ctor_by_raw.contains_key(raw)
        }
        _ => false,
    }
}

fn format_generics(type_params: &[String], bound: &str) -> String {
    if type_params.is_empty() {
        return String::new();
    }
    let inner = type_params
        .iter()
        .map(|tp| format!("{tp}{bound}"))
        .collect::<Vec<_>>()
        .join(", ");
    format!("<{inner}>")
}

fn format_item_path(module_name: &str, section: &str, ns: Option<&str>, name: &str) -> String {
    match ns {
        Some(ns) => format!("crate::{module_name}::{section}::{ns}::{name}"),
        None => format!("crate::{module_name}::{section}::{name}"),
    }
}

fn to_upper_camel(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for segment in input.split('_') {
        if segment.is_empty() {
            continue;
        }
        let chars: Vec<char> = segment.chars().collect();
        let mut start = 0usize;
        while start < chars.len() {
            let mut end = start + 1;
            if chars[start].is_ascii_uppercase() {
                let mut upper_run = 1usize;
                while end < chars.len() && chars[end].is_ascii_uppercase() {
                    end += 1;
                    upper_run += 1;
                }
                if upper_run > 1 && end < chars.len() && chars[end].is_ascii_lowercase() {
                    end -= 1;
                } else {
                    while end < chars.len() && !chars[end].is_ascii_uppercase() {
                        end += 1;
                    }
                }
            } else {
                while end < chars.len() && !chars[end].is_ascii_uppercase() {
                    end += 1;
                }
            }
            let word = &chars[start..end];
            if let Some((&first, rest)) = word.split_first() {
                out.push(first.to_ascii_uppercase());
                for &ch in rest {
                    out.push(ch.to_ascii_lowercase());
                }
            }
            start = end;
        }
    }
    out
}

fn to_snake_case(input: &str) -> String {
    input.to_ascii_lowercase()
}

fn escape_mod_ident(input: &str) -> String {
    escape_field_ident(&input.to_ascii_lowercase())
}

fn escape_field_ident(input: &str) -> String {
    match input {
        "self" | "Self" | "super" | "crate" => format!("{input}_"),
        "type" | "match" | "in" | "ref" | "move" | "loop" | "use" | "fn" | "mod" | "pub"
        | "async" | "await" | "dyn" | "where" | "static" | "const" | "struct" | "enum"
        | "trait" | "impl" | "for" | "if" | "else" | "while" | "let" | "mut" | "as" | "break"
        | "continue" | "extern" | "false" | "true" | "return" | "unsafe" | "abstract"
        | "become" | "box" | "do" | "final" | "macro" | "override" | "priv" | "try" | "typeof"
        | "unsized" | "virtual" | "yield" | "union" | "gen" => format!("r#{input}"),
        other if other.as_bytes().first().is_some_and(u8::is_ascii_digit) => format!("_{other}"),
        other => other.to_owned(),
    }
}

fn escape_type_ident(input: &str) -> String {
    match input {
        "Self" => "Self_".to_owned(),
        other if other.as_bytes().first().is_some_and(u8::is_ascii_digit) => format!("T{other}"),
        other => other.to_owned(),
    }
}
