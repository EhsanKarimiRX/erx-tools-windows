import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { AlignLeft, AlignRight, ListChecks, ListOrdered } from "lucide-react";
import { Schema, type Node as DocNode, type DOMOutputSpec } from "prosemirror-model";
import { EditorState, TextSelection, type Command } from "prosemirror-state";
import { EditorView } from "prosemirror-view";
import { baseKeymap } from "prosemirror-commands";
import { keymap } from "prosemirror-keymap";
import "prosemirror-view/style/prosemirror.css";
import type { LineStyle } from "./types";

type Format = Omit<LineStyle, "line">;
const plain: Format = { kind: "plain", align: "auto" };
const isCheck = (kind: string) => kind === "check" || kind === "done";

const schema = new Schema({
  nodes: {
    doc: { content: "paragraph+" },
    paragraph: {
      content: "text*",
      attrs: { kind: { default: "plain" }, align: { default: "auto" } },
      parseDOM: [{ tag: "p" }],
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

function documentFor(body: string, styles: LineStyle[]) {
  let index = 0;
  const lines = body.split(/\r?\n/).map((text, line) => {
    const attrs = styles[index]?.line === line ? styles[index++] : plain;
    return schema.node("paragraph", attrs, text ? schema.text(text) : undefined);
  });
  return schema.node("doc", null, lines);
}

function readDocument(doc: DocNode) {
  const lines: string[] = [];
  const styles: LineStyle[] = [];
  doc.forEach((node, _, line) => {
    const { kind, align } = node.attrs;
    lines.push(node.textContent);
    if (kind !== "plain" || align !== "auto") styles.push({ line, kind, align });
  });
  return { body: lines.join("\n"), styles };
}

export function markedText(body: string, styles: LineStyle[]) {
  if (!styles.length) return body;
  let index = 0;
  let number = 0;
  return body.split("\n").map((text, line) => {
    const kind = styles[index]?.line === line ? styles[index++].kind : "plain";
    if (kind === "number") return ++number + ". " + text;
    number = 0;
    if (isCheck(kind)) return (kind === "done" ? "- [x] " : "- [ ] ") + text;
    return text;
  }).join("\n");
}

function selectedLines(state: EditorState) {
  const { from, to } = state.selection;
  const lines: { pos: number; attrs: Format }[] = [];
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (from === to || pos + 1 < to) lines.push({ pos, attrs: node.attrs as Format });
    return false;
  });
  return lines;
}

const enter: Command = (state, dispatch) => {
  const tr = state.tr.deleteSelection();
  const { $from } = tr.selection;
  if (!$from.depth) return false;
  const { kind, align } = $from.parent.attrs;
  if (!$from.parent.content.size && kind !== "plain") {
    tr.setNodeMarkup($from.before(), undefined, { kind: "plain", align });
  } else {
    tr.split($from.pos, 1, [{
      type: schema.nodes.paragraph,
      attrs: { kind: kind === "done" ? "check" : kind, align },
    }]);
  }
  dispatch?.(tr.scrollIntoView());
  return true;
};

const actions = [
  { label: "Checklist", icon: ListChecks, value: "check" },
  { label: "Numbered list", icon: ListOrdered, value: "number" },
  { label: "Align left", icon: AlignLeft, value: "left" },
  { label: "Align right", icon: AlignRight, value: "right" },
] as const;

type Action = typeof actions[number]["value"];

function matches(attrs: Format, value: Action) {
  if (value === "check") return isCheck(attrs.kind);
  if (value === "number") return attrs.kind === value;
  return attrs.align === value;
}

interface Props {
  body: string;
  styles: LineStyle[];
  disabled: boolean;
  onChange: (body: string, styles: LineStyle[]) => void;
  renderActions: (paragraphToolbar: ReactNode) => ReactNode;
}

export default function NoteEditor(props: Props) {
  const host = useRef<HTMLDivElement>(null);
  const editor = useRef<EditorView | null>(null);
  const latest = useRef(props);
  const current = useRef({ body: props.body, styles: props.styles });
  const [pressed, setPressed] = useState<Action[]>([]);

  function refresh(state: EditorState) {
    const lines = selectedLines(state);
    setPressed(actions.filter(({ value }) =>
      lines.length && lines.every(({ attrs }) => matches(attrs, value))
    ).map(({ value }) => value));
  }

  useLayoutEffect(() => {
    const state = EditorState.create({
      doc: documentFor(props.body, props.styles),
      plugins: [keymap({ ...baseKeymap, Enter: enter, "Shift-Enter": enter })],
    });
    const view = new EditorView(host.current, {
      state,
      attributes: { role: "textbox", "aria-label": "Note text", "aria-multiline": "true", spellcheck: "false" },
      editable: () => !latest.current.disabled,
      // Only plain text enters from outside the encrypted editor.
      handleDOMEvents: {
        paste(view, event) {
          event.preventDefault();
          const text = event.clipboardData?.getData("text/plain");
          if (text && view.editable) view.pasteText(text.replace(/\r\n?/g, "\n"));
          return true;
        },
        drop: (_, event) => { event.preventDefault(); return true; },
        mousedown: (_, event) => {
          if (!(event.target as Element).closest("button")) return false;
          event.preventDefault();
          return true;
        },
        click(view, event) {
          const button = (event.target as Element).closest("button");
          if (!button || !view.editable) return false;
          const pos = view.posAtDOM(button.parentElement!, 0) - 1;
          const node = view.state.doc.nodeAt(pos);
          if (!node || !isCheck(node.attrs.kind)) return false;
          const kind = node.attrs.kind === "check" ? "done" : "check";
          view.dispatch(view.state.tr.setNodeMarkup(pos, undefined, { ...node.attrs, kind }));
          return true;
        },
      },
      dispatchTransaction(tr) {
        const next = view.state.apply(tr);
        view.updateState(next);
        refresh(next);
        if (!tr.docChanged) return;
        const content = readDocument(next.doc);
        current.current = content;
        latest.current.onChange(content.body, content.styles);
      },
    });
    editor.current = view;
    refresh(state);
    return () => { view.destroy(); editor.current = null; };
  }, []);

  useLayoutEffect(() => {
    const view = editor.current!;
    const wasDisabled = latest.current.disabled;
    latest.current = props;
    if (wasDisabled !== props.disabled) view.setProps({ editable: () => !props.disabled });
    if (current.current.body === props.body && current.current.styles === props.styles) return;
    current.current = props;
    const doc = documentFor(props.body, props.styles);
    const pos = Math.min(view.state.selection.from, doc.content.size - 1);
    const state = EditorState.create({
      doc, plugins: view.state.plugins, selection: TextSelection.near(doc.resolve(pos)),
    });
    view.updateState(state);
    refresh(state);
  }, [props]);

  function format(value: Action) {
    const view = editor.current!;
    const lines = selectedLines(view.state);
    const clear = lines.every(({ attrs }) => matches(attrs, value));
    const tr = view.state.tr;
    for (const { pos, attrs } of lines) {
      const next = { ...attrs };
      if (value === "left" || value === "right") next.align = clear ? "auto" : value;
      else if (clear) next.kind = "plain";
      else if (!(value === "check" && attrs.kind === "done")) next.kind = value;
      tr.setNodeMarkup(pos, undefined, next);
    }
    view.dispatch(tr);
    view.focus();
  }

  return (
    <>
      <div ref={host} className="nw-editor-body" inert={props.disabled} />
      {props.renderActions(
        <div className="nw-format" role="group" aria-label="Paragraph">
          {actions.map(({ label, icon: Icon, value }) => (
            <button key={value} type="button" className="nw-toolbar-btn" title={label}
              aria-label={label} aria-pressed={pressed.includes(value)} disabled={props.disabled}
              onMouseDown={(event) => event.preventDefault()} onClick={() => format(value)}>
              <Icon size={17} aria-hidden="true" />
            </button>
          ))}
        </div>
      )}
    </>
  );
}
