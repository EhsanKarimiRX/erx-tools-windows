import { Schema, type Node as DocNode, type DOMOutputSpec, type MarkSpec } from "prosemirror-model";
import { inks, sizes, type LineStyle, type TextRun } from "./types";

export type Format = Pick<LineStyle, "kind" | "align">;
const plain: Format = { kind: "plain", align: "auto" };
export const isCheck = (kind: string) => kind === "check" || kind === "done";

export function customInk(value: unknown): value is `#${string}` {
  return typeof value === "string" && /^#[0-9a-f]{6}$/i.test(value);
}

function attributeMark(name: string, values: readonly (string | number)[]): MarkSpec {
  return {
    attrs: { value: {} },
    toDOM(mark) {
      const { value } = mark.attrs;
      if (!customInk(value)) return ["span", { [`data-${name}`]: value }, 0];
      const span = document.createElement("span");
      span.dataset[name] = value;
      span.style.setProperty(name === "color" ? "color" : "--marker", value);
      return span;
    },
    parseDOM: [{
      tag: `span[data-${name}]`,
      getAttrs(element) {
        const raw = element.dataset[name];
        const value = name === "size" ? Number(raw) : raw;
        if (value && (values.includes(value) || (name !== "size" && customInk(value)))) return { value };
        return false;
      },
    }],
  };
}

export const schema = new Schema({
  marks: {
    size: attributeMark("size", sizes),
    color: attributeMark("color", inks),
    highlight: attributeMark("highlight", inks),
    bold: { toDOM: () => ["strong", 0], parseDOM: [{ tag: "strong" }] },
    italic: { toDOM: () => ["em", 0], parseDOM: [{ tag: "em" }] },
    underline: { toDOM: () => ["u", 0], parseDOM: [{ tag: "u" }] },
    strike: { toDOM: () => ["s", 0], parseDOM: [{ tag: "s" }] },
  },
  nodes: {
    doc: { content: "paragraph+" },
    paragraph: {
      content: "text*",
      attrs: { kind: { default: "plain" }, align: { default: "auto" } },
      parseDOM: [{ tag: "p", getAttrs: element => ({
        kind: element.dataset.kind ?? "plain", align: element.dataset.align ?? "auto",
      }) }],
      toDOM(node): DOMOutputSpec {
        const { kind, align } = node.attrs;
        const attrs = { dir: "auto", "data-kind": kind, "data-align": align };
        if (!isCheck(kind)) return ["p", attrs, 0];
        return ["p", attrs,
          ["button", {
            type: "button", role: "checkbox", contenteditable: "false",
            "aria-checked": String(kind === "done"),
            "aria-label": kind === "done" ? "Mark incomplete" : "Mark complete",
          }],
          ["span", 0],
        ];
      },
    },
    text: {},
  },
});

export function documentFor(body: string, styles: LineStyle[]) {
  let index = 0;
  const lines = body.split(/\r?\n/).map((text, line) => {
    const style = styles[index]?.line === line ? styles[index++] : undefined;
    const children: DocNode[] = [];
    let cursor = 0;
    for (const { from, to, ...format } of style?.runs ?? []) {
      if (cursor < from) children.push(schema.text(text.slice(cursor, from)));
      const marks = Object.entries(format)
        .filter(([, value]) => value)
        .map(([name, value]) => schema.mark(name, { value }));
      children.push(schema.text(text.slice(from, to), marks));
      cursor = to;
    }
    if (cursor < text.length) children.push(schema.text(text.slice(cursor)));
    return schema.node("paragraph", style ?? plain, children);
  });
  return schema.node("doc", null, lines);
}

export function readDocument(doc: DocNode) {
  const lines: string[] = [];
  const styles: LineStyle[] = [];
  doc.forEach((node, _, line) => {
    const { kind, align } = node.attrs;
    lines.push(node.textContent);
    const runs: TextRun[] = [];
    node.forEach((child, from) => {
      if (!child.marks.length) return;
      const format = Object.fromEntries(child.marks.map(mark =>
        [mark.type.name, mark.attrs.value ?? true]
      ));
      runs.push({ from, to: from + child.nodeSize, ...format });
    });
    if (runs.length) styles.push({ line, kind, align, runs });
    else if (kind !== "plain" || align !== "auto") styles.push({ line, kind, align });
  });
  return { body: lines.join("\n"), styles };
}
