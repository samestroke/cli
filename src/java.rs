//! Java sources to [`Type`]s: declarations, members, supertypes and field associations between
//! the scanned types. References to types outside the sources (the JDK, libraries) are dropped.

use std::collections::BTreeSet;

use tree_sitter::{Node, Parser};

use crate::diagram::{ElementKind, Member, Relation, RelationKind, Type, Visibility, qualify};

/// A parsed source file. `has_errors` is set when the parser had to recover from invalid syntax.
pub struct File {
    pub types: Vec<Pending>,
    pub has_errors: bool,
}

/// A type whose references are not resolved yet: that needs every file's declarations.
pub struct Pending {
    ty: Type,
    scope: Scope,
    /// Enclosing type ids, innermost first, starting with this type.
    enclosing: Vec<String>,
    /// Type parameter names visible in the body (this type's and its enclosing types').
    type_params: Vec<String>,
    supertypes: Vec<(Vec<String>, RelationKind)>,
    /// Field name and every type name its declared type mentions.
    fields: Vec<(String, Vec<String>)>,
}

/// What a compilation unit's names resolve against.
#[derive(Clone, Default)]
struct Scope {
    package: String,
    /// `import a.b.C;`
    single: Vec<String>,
    /// `import a.b.*;`
    on_demand: Vec<String>,
}

pub fn parse(src: &str) -> File {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_java::LANGUAGE.into())
        .expect("Java grammar matches the tree-sitter version");
    let tree = parser.parse(src, None).expect("parser has a language");
    let root = tree.root_node();
    let mut scope = Scope::default();
    let mut types = Vec::new();
    for node in named_children(root) {
        match node.kind() {
            "package_declaration" => {
                if let Some(name) = named_children(node).find(|n| is_name(n.kind())) {
                    scope.package = compact(text(name, src));
                }
            }
            "import_declaration" => {
                let is_static = children(node).any(|n| n.kind() == "static");
                let wildcard = children(node).any(|n| n.kind() == "asterisk");
                if let Some(name) = named_children(node).find(|n| is_name(n.kind()))
                    && !is_static
                {
                    let name = compact(text(name, src));
                    if wildcard {
                        scope.on_demand.push(name);
                    } else {
                        scope.single.push(name);
                    }
                }
            }
            _ => {}
        }
    }
    for node in named_children(root) {
        declare(node, src, &scope, &[], &[], &mut types);
    }
    File {
        types,
        has_errors: root.has_error(),
    }
}

/// Resolves every reference against the types of all files and keeps the ones that hit.
pub fn resolve(files: Vec<File>) -> Vec<Type> {
    let mut known = BTreeSet::new();
    let pending: Vec<Pending> = files
        .into_iter()
        .flat_map(|f| f.types)
        .filter(|p| {
            let fresh = known.insert(p.ty.id());
            if !fresh {
                eprintln!(
                    "samestroke: `{}` is declared twice, keeping the first",
                    p.ty.id()
                );
            }
            fresh
        })
        .collect();
    pending
        .into_iter()
        .map(|p| {
            let find = |name: &str| resolve_name(name, &p, &known);
            let mut ty = p.ty.clone();
            for (names, kind) in &p.supertypes {
                if let Some(to) = names.first().and_then(|n| find(n)) {
                    ty.relations.push(Relation {
                        to,
                        kind: *kind,
                        label: None,
                    });
                }
            }
            for (field, names) in &p.fields {
                let targets: BTreeSet<String> = names.iter().filter_map(|n| find(n)).collect();
                ty.relations.extend(targets.into_iter().map(|to| Relation {
                    to,
                    kind: RelationKind::DirectedAssociation,
                    label: Some(field.clone()),
                }));
            }
            ty
        })
        .collect()
}

fn declare(
    node: Node,
    src: &str,
    scope: &Scope,
    enclosing: &[String],
    outer_params: &[String],
    out: &mut Vec<Pending>,
) {
    let kind = match node.kind() {
        "class_declaration" if has_modifier(node, src, "abstract") => ElementKind::AbstractClass,
        "class_declaration" => ElementKind::Class,
        "interface_declaration" => ElementKind::Interface,
        "enum_declaration" => ElementKind::Enum,
        "record_declaration" => ElementKind::Record,
        "annotation_type_declaration" => ElementKind::Annotation,
        _ => return,
    };
    let Some(name) = node.child_by_field_name("name") else {
        return;
    };
    let name = text(name, src);
    let (package, name) = match enclosing.first() {
        Some(outer) => {
            let outer_name = outer.strip_prefix(&scope.package).unwrap_or(outer);
            let outer_name = outer_name.trim_start_matches('.');
            (scope.package.clone(), format!("{outer_name}${name}"))
        }
        None => (scope.package.clone(), name.to_string()),
    };
    let id = qualify(&package, &name);
    let mut chain = vec![id.clone()];
    chain.extend_from_slice(enclosing);

    let type_parameters = node.child_by_field_name("type_parameters");
    let mut type_params = outer_params.to_vec();
    type_params.extend(type_parameters.into_iter().flat_map(|tp| {
        named_children(tp)
            .filter_map(|p| named_children(p).find(|n| n.kind() == "type_identifier"))
            .map(|n| text(n, src).to_string())
            .collect::<Vec<_>>()
    }));

    let is_interface = matches!(kind, ElementKind::Interface | ElementKind::Annotation);
    let mut supertypes = Vec::new();
    if let Some(sup) = node.child_by_field_name("superclass") {
        for t in named_children(sup) {
            supertypes.push((type_names(t, src), RelationKind::Extension));
        }
    }
    let lists = [
        (
            node.child_by_field_name("interfaces"),
            RelationKind::Implementation,
        ),
        (
            children(node).find(|n| n.kind() == "extends_interfaces"),
            RelationKind::Extension,
        ),
    ];
    for (clause, kind) in lists {
        let Some(list) = clause.and_then(|c| named_children(c).find(|n| n.kind() == "type_list"))
        else {
            continue;
        };
        for t in named_children(list) {
            supertypes.push((type_names(t, src), kind));
        }
    }

    let mut members = Vec::new();
    let mut fields = Vec::new();
    if let Some(params) = node.child_by_field_name("parameters") {
        // record components
        for p in named_children(params) {
            if let Some((name, ty)) = parameter(p, src) {
                members.push(Member {
                    visibility: Visibility::None,
                    is_static: false,
                    is_abstract: false,
                    signature: format!("{name}: {}", type_text(ty, src)),
                });
                fields.push((name.to_string(), type_names(ty, src)));
            }
        }
    }

    let mut nested = Vec::new();
    if let Some(body) = node.child_by_field_name("body") {
        let mut decls: Vec<Node> = Vec::new();
        for child in named_children(body) {
            match child.kind() {
                "enum_constant" => {
                    if let Some(n) = child.child_by_field_name("name") {
                        members.push(Member {
                            visibility: Visibility::None,
                            is_static: false,
                            is_abstract: false,
                            signature: text(n, src).to_string(),
                        });
                    }
                }
                "enum_body_declarations" => decls.extend(named_children(child)),
                _ => decls.push(child),
            }
        }
        for d in decls {
            match d.kind() {
                "field_declaration" | "constant_declaration" => {
                    let Some(ty) = d.child_by_field_name("type") else {
                        continue;
                    };
                    let is_static = is_interface || has_modifier(d, src, "static");
                    let mut cursor = d.walk();
                    for declarator in d.children_by_field_name("declarator", &mut cursor) {
                        let Some(name) = declarator.child_by_field_name("name") else {
                            continue;
                        };
                        let name = text(name, src);
                        let dims = declarator
                            .child_by_field_name("dimensions")
                            .map_or(String::new(), |n| compact(text(n, src)));
                        members.push(Member {
                            visibility: visibility(d, src, is_interface),
                            is_static,
                            is_abstract: false,
                            signature: format!("{name}: {}{dims}", type_text(ty, src)),
                        });
                        if !is_static {
                            fields.push((name.to_string(), type_names(ty, src)));
                        }
                    }
                }
                "method_declaration"
                | "constructor_declaration"
                | "compact_constructor_declaration"
                | "annotation_type_element_declaration" => {
                    if let Some(m) = method(d, src, is_interface) {
                        members.push(m);
                    }
                }
                _ => nested.push(d),
            }
        }
    }

    let generics = type_parameters.map(|tp| {
        let t = type_text(tp, src);
        t[1..t.len() - 1].to_string()
    });
    out.push(Pending {
        ty: Type {
            package,
            name,
            kind,
            generics,
            members,
            relations: Vec::new(),
        },
        scope: scope.clone(),
        enclosing: chain.clone(),
        type_params: type_params.clone(),
        supertypes,
        fields,
    });
    for n in nested {
        declare(n, src, scope, &chain, &type_params, out);
    }
}

fn method(node: Node, src: &str, in_interface: bool) -> Option<Member> {
    let name = text(node.child_by_field_name("name")?, src);
    let mut params = Vec::new();
    if let Some(list) = node.child_by_field_name("parameters") {
        for p in named_children(list) {
            if let Some((name, ty)) = parameter(p, src) {
                let spread = if p.kind() == "spread_parameter" {
                    "..."
                } else {
                    ""
                };
                params.push(format!("{name}: {}{spread}", type_text(ty, src)));
            }
        }
    }
    let mut signature = format!("{name}({})", params.join(", "));
    if let Some(ty) = node.child_by_field_name("type")
        && ty.kind() != "void_type"
    {
        let dims = node
            .child_by_field_name("dimensions")
            .map_or(String::new(), |n| compact(text(n, src)));
        signature.push_str(&format!(": {}{dims}", type_text(ty, src)));
    }
    let is_static = has_modifier(node, src, "static");
    Some(Member {
        visibility: visibility(node, src, in_interface),
        is_static,
        is_abstract: !in_interface && has_modifier(node, src, "abstract"),
        signature,
    })
}

/// Name and type node of a formal, spread or record-component parameter.
fn parameter<'t>(p: Node<'t>, src: &'t str) -> Option<(&'t str, Node<'t>)> {
    match p.kind() {
        "formal_parameter" => Some((
            text(p.child_by_field_name("name")?, src),
            p.child_by_field_name("type")?,
        )),
        "spread_parameter" => {
            let ty = named_children(p).find(|n| n.kind() != "modifiers")?;
            let decl = named_children(p).find(|n| n.kind() == "variable_declarator")?;
            Some((text(decl.child_by_field_name("name")?, src), ty))
        }
        _ => None,
    }
}

fn visibility(node: Node, src: &str, in_interface: bool) -> Visibility {
    if has_modifier(node, src, "public") {
        Visibility::Public
    } else if has_modifier(node, src, "protected") {
        Visibility::Protected
    } else if has_modifier(node, src, "private") {
        Visibility::Private
    } else if in_interface {
        Visibility::Public
    } else {
        Visibility::Package
    }
}

fn has_modifier(node: Node, src: &str, keyword: &str) -> bool {
    children(node)
        .find(|n| n.kind() == "modifiers")
        .is_some_and(|m| children(m).any(|k| text(k, src) == keyword))
}

/// The type as written, without annotations.
fn type_text(ty: Node, src: &str) -> String {
    let mut out = String::new();
    write_type(ty, src, &mut out);
    out
}

fn write_type(node: Node, src: &str, out: &mut String) {
    if matches!(node.kind(), "annotation" | "marker_annotation") {
        return;
    }
    if node.child_count() == 0 {
        let t = text(node, src);
        if t == "," {
            out.push_str(", ");
        } else {
            if t.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
                && out.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')
            {
                out.push(' ');
            }
            out.push_str(t);
        }
        return;
    }
    for child in children(node) {
        write_type(child, src, out);
    }
}

/// Every class name a type mentions: `Map<Key, List<a.b.Value>>` gives `Map`, `Key`, `List`,
/// `a.b.Value`, outermost first.
fn type_names(node: Node, src: &str) -> Vec<String> {
    let mut out = Vec::new();
    collect_names(node, src, &mut out);
    out
}

fn collect_names(node: Node, src: &str, out: &mut Vec<String>) {
    match node.kind() {
        "type_identifier" => out.push(text(node, src).to_string()),
        "scoped_type_identifier" => {
            let mut name = String::new();
            write_type(node, src, &mut name);
            out.push(name);
        }
        "annotation" | "marker_annotation" => {}
        _ => {
            for child in named_children(node) {
                collect_names(child, src, out);
            }
        }
    }
}

/// Resolves a simple or dotted type name used inside `p` to a scanned type id, the way javac
/// looks it up: member types of the enclosing types, single-type imports, the same package,
/// on-demand imports, and finally a fully qualified name.
fn resolve_name(name: &str, p: &Pending, known: &BTreeSet<String>) -> Option<String> {
    let mut segments = name.split('.');
    let head = segments.next()?;
    let rest: Vec<&str> = segments.collect();
    if rest.is_empty() && p.type_params.iter().any(|t| t == head) {
        return None;
    }
    let scope = &p.scope;
    let base = p
        .enclosing
        .iter()
        .map(|e| format!("{e}${head}"))
        .find(|id| known.contains(id))
        .or_else(|| {
            scope
                .single
                .iter()
                .filter(|i| i.rsplit('.').next() == Some(head))
                .find_map(|i| qualified_id(i, known))
        })
        .or_else(|| {
            let id = qualify(&scope.package, head);
            known.contains(&id).then_some(id)
        })
        .or_else(|| {
            scope
                .on_demand
                .iter()
                .find_map(|i| qualified_id(&format!("{i}.{head}"), known))
        });
    match base {
        Some(base) => {
            let id = rest.iter().fold(base, |id, s| format!("{id}${s}"));
            known.contains(&id).then_some(id)
        }
        None if !rest.is_empty() => qualified_id(name, known),
        None => None,
    }
}

/// `a.b.Outer.Inner` to the id of a scanned type, trying the dots from the right as nesting.
fn qualified_id(name: &str, known: &BTreeSet<String>) -> Option<String> {
    let mut id = name.to_string();
    loop {
        if known.contains(&id) {
            return Some(id);
        }
        let dot = id.rfind('.')?;
        id.replace_range(dot..=dot, "$");
    }
}

fn is_name(kind: &str) -> bool {
    matches!(kind, "identifier" | "scoped_identifier")
}

fn text<'s>(node: Node, src: &'s str) -> &'s str {
    &src[node.byte_range()]
}

fn compact(s: &str) -> String {
    s.split_whitespace().collect()
}

fn children(node: Node) -> impl Iterator<Item = Node> {
    (0..node.child_count()).filter_map(move |i| node.child(i))
}

fn named_children(node: Node) -> impl Iterator<Item = Node> {
    (0..node.named_child_count()).filter_map(move |i| node.named_child(i as u32))
}
