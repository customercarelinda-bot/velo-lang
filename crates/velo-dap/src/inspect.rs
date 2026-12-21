//! A stopped snapshot owns its values. DAP references never encode native
//! addresses. Drop the entire tree when resuming and never reuse its ids.
use crate::{eval, source::Client};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
pub struct Stop {
    pub reason: String,
    #[serde(default)]
    pub step: bool,
    pub frames: Vec<Frame>,
}

#[derive(Deserialize)]
pub struct Frame {
    pub name: String,
    pub path: String,
    pub line: u32,
    pub column: u32,
    pub variables: Vec<Var>,
    #[serde(skip)]
    id: u32,
}

#[derive(Deserialize)]
pub struct Var {
    pub name: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub value: String,
    pub len: Option<usize>,
    #[serde(default)]
    pub children: Vec<Var>,
    #[serde(skip)]
    pub reference: u32,
}

fn ids(vars: &mut [Var], next: &mut u32) {
    for v in vars {
        if !v.children.is_empty() {
            *next += 1;
            v.reference = *next;
            ids(&mut v.children, next);
        }
    }
}
fn children(vars: &[Var], id: u32) -> Option<&[Var]> {
    for v in vars {
        if v.reference == id {
            return Some(&v.children);
        }
        if let Some(child) = children(&v.children, id) {
            return Some(child);
        }
    }
    None
}

fn page<'a, T>(items: &'a [T], args: &Value, start: &str, count: &str) -> &'a [T] {
    let start = (args[start].as_u64().unwrap_or(0) as usize).min(items.len());
    let size = args[count]
        .as_u64()
        .filter(|&n| n > 0)
        .unwrap_or(items.len() as u64);
    &items[start..start.saturating_add(size as usize).min(items.len())]
}

impl Stop {
    pub fn number(&mut self, next: &mut u32) {
        for frame in &mut self.frames {
            *next += 1;
            frame.id = *next;
            ids(&mut frame.variables, next);
        }
    }
    fn frame(&self, args: &Value) -> Result<&Frame, String> {
        let Some(id) = args["frameId"].as_u64() else {
            return self.frames.first().ok_or_else(|| "Empty call stack".into());
        };
        self.frames
            .iter()
            .find(|f| f.id as u64 == id)
            .ok_or_else(|| "Frame is no longer available".into())
    }

    pub fn request(&self, cmd: &str, args: &Value, client: &Client) -> Result<Value, String> {
        Ok(match cmd {
            "stackTrace" => {
                let mut list = Vec::new();
                for f in page(&self.frames, args, "startFrame", "levels") {
                    let path = client.path(&f.path)?;
                    list.push(
                        json!({"id":f.id,"name":f.name,"source":client.source(&path),
                        "line":client.line(f.line),"column":client.column(f.column)}),
                    );
                }
                json!({"stackFrames":list,"totalFrames":self.frames.len()})
            }
            "scopes" => {
                let f = self.frame(args)?;
                json!({"scopes":[{"name":"Locals","presentationHint":"locals","variablesReference":f.id,
                    "namedVariables":f.variables.len(),"expensive":false}]})
            }
            "variables" => {
                let id = args["variablesReference"]
                    .as_u64()
                    .and_then(|n| u32::try_from(n).ok())
                    .filter(|n| *n > 0)
                    .ok_or("Invalid variablesReference")?;
                let items = self
                    .frames
                    .iter()
                    .find_map(|f| {
                        if f.id == id {
                            Some(&f.variables[..])
                        } else {
                            children(&f.variables, id)
                        }
                    })
                    .ok_or("Variable reference expired")?;
                let selected: Vec<_> = items
                    .iter()
                    .filter(|v| match args["filter"].as_str() {
                        Some("named") => !v.name.starts_with('['),
                        Some("indexed") => v.name.starts_with('['),
                        _ => true,
                    })
                    .collect();
                let values=page(&selected,args,"start","count").iter().map(|v|{
                    json!({"name":v.name,"type":v.ty,"value":v.value,"variablesReference":v.reference})
                }).collect::<Vec<_>>();
                json!({"variables":values})
            }
            "evaluate" => {
                let frame = self.frame(args)?;
                let e = eval::parse(args["expression"].as_str().ok_or("Expected expression")?)?;
                eval::evaluate(&e, &frame.variables)?.result()
            }
            _ => return Err(format!("Unsupported request {cmd}")),
        })
    }
}
