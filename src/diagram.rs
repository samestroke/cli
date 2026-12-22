//! Language-neutral class model extracted from source code, and its PlantUML rendering.

use std::collections::BTreeMap;
use std::fmt::Write;

/// What a type is declared as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElementKind {
    Class,
    AbstractClass,
    Interface,
    Enum,
    Record,
    Annotation,
}

impl ElementKind {
    fn keyword(self) -> &'static str {
        match self {
            Self::Class => "class",
            Self::AbstractClass => "abstract class",
            Self::Interface => "interface",
            Self::Enum => "enum",
            Self::Record => "record",
            Self::Annotation => "annotation",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RelationKind {
    /// `extends`
    Extension,
    /// `implements`
    Implementation,
    /// A field whose type mentions the other type.
    DirectedAssociation,
}

impl RelationKind {
    fn arrow(self) -> &'static str {
        match self {
            Self::Extension => "--|>",
            Self::Implementation => "..|>",
            Self::DirectedAssociation => "-->",
        }
    }
}

/// A type declared in the scanned sources.
#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    /// Dotted package name, empty for the default package.
    pub package: String,
    /// Name inside the package; nested types are joined with `$` (`Outer$Inner`).
    pub name: String,
    pub kind: ElementKind,
    /// Type parameters as written, without the angle brackets (`K, V extends Comparable<V>`).
    pub generics: Option<String>,
    pub members: Vec<Member>,
    /// Relations to other scanned types, by id.
    pub relations: Vec<Relation>,
}

impl Type {
    /// Fully qualified id, as the relations name the type.
    pub fn id(&self) -> String {
        qualify(&self.package, &self.name)
    }
}

pub fn qualify(package: &str, name: &str) -> String {
    if package.is_empty() {
        name.to_string()
    } else {
        format!("{package}.{name}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Visibility {
    Public,
    Protected,
    Package,
    Private,
    /// No marker: enum constants, record components.
    None,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Member {
    pub visibility: Visibility,
    pub is_static: bool,
    pub is_abstract: bool,
    /// UML signature: `name: Type` or `name(param: Type): Result`.
    pub signature: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Relation {
    pub to: String,
    pub kind: RelationKind,
    pub label: Option<String>,
}

/// Renders the types as one PlantUML class diagram: a block per package, then every relation at
/// the root with fully qualified names so each one resolves to exactly the scanned types.
pub fn render(types: &[Type]) -> String {
    let mut packages: BTreeMap<&str, Vec<&Type>> = BTreeMap::new();
    for t in types {
        packages.entry(&t.package).or_default().push(t);
    }
    let mut out = String::from("@startuml\n");
    for (package, mut types) in packages {
        types.sort_by(|a, b| a.name.cmp(&b.name));
        out.push('\n');
        let indent = if package.is_empty() {
            ""
        } else {
            writeln!(out, "package {package} {{").unwrap();
            "    "
        };
        for t in types {
            declaration(&mut out, indent, t);
        }
        if !package.is_empty() {
            out.push_str("}\n");
        }
    }

    let mut relations: Vec<(String, &Relation)> = types
        .iter()
        .flat_map(|t| t.relations.iter().map(move |r| (t.id(), r)))
        .collect();
    relations.sort_by(|a, b| (&a.0, &a.1.to).cmp(&(&b.0, &b.1.to)));
    if !relations.is_empty() {
        out.push('\n');
    }
    for (from, r) in relations {
        write!(out, "{from} {} {}", r.kind.arrow(), r.to).unwrap();
        if let Some(label) = &r.label {
            write!(out, " : {label}").unwrap();
        }
        out.push('\n');
    }
    out.push_str("\n@enduml\n");
    out
}

fn declaration(out: &mut String, indent: &str, t: &Type) {
    write!(out, "{indent}{} {}", t.kind.keyword(), t.name).unwrap();
    if let Some(g) = &t.generics {
        write!(out, "<{g}>").unwrap();
    }
    if t.members.is_empty() {
        out.push('\n');
        return;
    }
    out.push_str(" {\n");
    for m in &t.members {
        out.push_str(indent);
        out.push_str("    ");
        if m.is_static {
            out.push_str("{static} ");
        }
        if m.is_abstract {
            out.push_str("{abstract} ");
        }
        out.push_str(match m.visibility {
            Visibility::Public => "+",
            Visibility::Protected => "#",
            Visibility::Package => "~",
            Visibility::Private => "-",
            Visibility::None => "",
        });
        out.push_str(&m.signature);
        out.push('\n');
    }
    writeln!(out, "{indent}}}").unwrap();
}
