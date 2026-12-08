// A line of text. With `onCommit` it is committed when the person is done with it (Enter, or
// leaving the field), not on every key: what it changes is a command with an entry in the
// history, and Escape puts back what was there. A form that is sent as a whole (a search)
// follows the text with `onChange` instead and is sent with Enter through `onSubmit`.
import { useEffect, useRef, useState } from 'react';
import { Input, Label, Text, TextField as AriaTextField } from 'react-aria-components';

export interface TextFieldProps {
  label: string;
  note?: string;
  value: string;
  placeholder?: string;
  /** A value is needed: clearing it puts the old value back instead of committing an empty one. */
  isRequired?: boolean;
  /** Called with the trimmed text when it differs from `value`. */
  onCommit?: (value: string) => void;
  /** Called with the text on every change. */
  onChange?: (value: string) => void;
  /** Called with the text on Enter. */
  onSubmit?: (value: string) => void;
}

export function TextField({ label, note, value, placeholder, isRequired, onCommit, onChange, onSubmit }: TextFieldProps) {
  const [draft, setDraft] = useState(value);
  // what was committed last and is on its way: Enter and then leaving the field commit once,
  // though `value` only follows when the change has come back
  const sent = useRef<string | null>(null);
  // a new value from elsewhere (an agent, undo) replaces what the field shows
  useEffect(() => {
    setDraft(value);
    sent.current = null;
  }, [value]);
  const commit = () => {
    if (!onCommit) return;
    const next = draft.trim();
    if (isRequired && !next) {
      setDraft(value);
      return;
    }
    if (next !== value && next !== sent.current) {
      sent.current = next;
      onCommit(next);
    }
    setDraft(next);
  };
  return (
    <AriaTextField
      className="lg-field"
      value={draft}
      {...(isRequired ? { isRequired: true } : {})}
      onChange={(next) => {
        // typed again: the same text may be committed again (the first try may have failed)
        sent.current = null;
        setDraft(next);
        onChange?.(next);
      }}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') {
          commit();
          onSubmit?.(draft);
        }
        if (e.key === 'Escape' && onCommit) setDraft(value);
      }}
    >
      <Label className="lg-label">{label}</Label>
      <Input className="lg-input lg-input--text" {...(placeholder ? { placeholder } : {})} />
      {note && (
        <Text slot="description" className="lg-note">
          {note}
        </Text>
      )}
    </AriaTextField>
  );
}
