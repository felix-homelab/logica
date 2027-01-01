// A release's changelog, read as the little Markdown it uses: headings, lists, paragraphs, **bold**
// and `code`. The text comes from the network and stays text here; ReleaseNotes.tsx makes React
// elements of it, never HTML. Whatever is not understood is shown as it was written.

export type Inline = { kind: 'text' | 'code'; text: string } | { kind: 'strong'; parts: Inline[] };

export type Block =
  /** `level` is the HTML one: below the dialog's title (2), and none is skipped. */
  | { kind: 'heading'; level: number; parts: Inline[] }
  | { kind: 'paragraph'; parts: Inline[] }
  | { kind: 'list'; ordered: boolean; start: number; items: Block[][] }
  /** lines that keep their breaks: code fences, tables, quotes */
  | { kind: 'lines'; text: string };

const HEADING = /^ {0,3}(#{1,6})[ \t]+(.*)$/;
const ITEM = /^( *)([-*+]|(\d{1,9})[.)])( +)(.*)$/;
const FENCE = /^ *```/;
const AS_WRITTEN = /^ *[|>]/;
/** Lists in lists beyond this are plain text: a hostile line of "- - - ..." must end. */
const DEPTH = 5;

const indent = (line: string) => line.length - line.trimStart().length;

/** Links become their text and the address; bold and code are marked; the rest is text. */
export function inline(text: string): Inline[] {
  const plain = text.replace(/\[([^[\]]*)\]\(([^()\s]*)\)/g, (_, label: string, url: string) => (label === url ? url : `${label} (${url})`));
  return marked(plain);
}

function marked(text: string): Inline[] {
  const parts: Inline[] = [];
  let done = 0;
  for (const m of text.matchAll(/`([^`]+)`|\*\*([^*]+)\*\*/g)) {
    if (m.index > done) parts.push({ kind: 'text', text: text.slice(done, m.index) });
    parts.push(m[1] !== undefined ? { kind: 'code', text: m[1] } : { kind: 'strong', parts: marked(m[2]!) });
    done = m.index + m[0].length;
  }
  if (done < text.length) parts.push({ kind: 'text', text: text.slice(done) });
  return parts;
}

export function releaseNotes(notes: string): Block[] {
  return blocks(notes.replace(/\t/g, '    ').split(/\r\n?|\n/), 0, []);
}

/** `headings` holds the Markdown levels of the headings that the next one may be below. */
function blocks(lines: string[], depth: number, headings: number[]): Block[] {
  const out: Block[] = [];
  let words: string[] = [];
  const end = () => {
    if (words.length) out.push({ kind: 'paragraph', parts: inline(words.join(' ')) });
    words = [];
  };
  let i = 0;
  while (i < lines.length) {
    const line = lines[i]!;
    const heading = HEADING.exec(line);
    const item = depth < DEPTH ? ITEM.exec(line) : null;
    if (!line.trim()) {
      end();
      i++;
    } else if (FENCE.test(line)) {
      end();
      const held: string[] = [];
      for (i++; i < lines.length && !FENCE.test(lines[i]!); i++) held.push(lines[i]!);
      i++;
      out.push({ kind: 'lines', text: held.join('\n') });
    } else if (AS_WRITTEN.test(line)) {
      end();
      const held: string[] = [];
      for (; i < lines.length && AS_WRITTEN.test(lines[i]!); i++) held.push(lines[i]!.trim());
      out.push({ kind: 'lines', text: held.join('\n') });
    } else if (heading) {
      end();
      const level = heading[1]!.length;
      while (headings.length && headings.at(-1)! >= level) headings.pop();
      headings.push(level);
      out.push({ kind: 'heading', level: Math.min(6, 2 + headings.length), parts: inline(heading[2]!.trim()) });
      i++;
      // as in Markdown, a number only breaks into running text when it is a 1
    } else if (item && !(words.length && item[3] !== undefined && Number(item[3]) !== 1)) {
      end();
      i = list(lines, i, depth, headings, out);
    } else {
      words.push(line.trim());
      i++;
    }
  }
  end();
  return out;
}

/** Reads the list that starts at `lines[from]` into `out` and says which line comes after it. */
function list(lines: string[], from: number, depth: number, headings: number[], out: Block[]): number {
  const first = ITEM.exec(lines[from]!)!;
  const margin = first[1]!.length;
  const ordered = first[3] !== undefined;
  const items: Block[][] = [];
  let i = from;
  for (let m: RegExpExecArray | null = first; m && m[1]!.length <= margin && (m[3] !== undefined) === ordered; m = ITEM.exec(lines[i] ?? '')) {
    const column = m[0].length - m[5]!.length;
    const held = [m[5]!];
    let blank = false;
    for (i++; i < lines.length; i++) {
      const line = lines[i]!;
      if (!line.trim()) {
        blank = true;
        held.push('');
        continue;
      }
      const deeper = indent(line) > margin;
      // an unindented line goes on with the item's sentence, unless it begins something else
      if (!deeper && (blank || ITEM.test(line) || HEADING.test(line) || FENCE.test(line) || AS_WRITTEN.test(line))) break;
      blank = false;
      held.push(line.slice(Math.min(column, indent(line))));
    }
    items.push(blocks(held, depth + 1, headings));
  }
  out.push({ kind: 'list', ordered, start: Number(first[3] ?? 1), items });
  return i;
}
