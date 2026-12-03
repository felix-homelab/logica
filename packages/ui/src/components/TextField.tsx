// A line of text that is committed when the person is done with it (Enter, or leaving the
// field), not on every key: what it changes is a command with an entry in the history. Escape
// puts back what was there.
import { useEffect, useState } from 'react';
import { Input, Label, Text, TextField as AriaTextField } from 'react-aria-components';

export interface TextFieldProps {
  label: string;
  note?: string;
  value: string;
  placeholder?: string;
  /** Called with the trimmed text when it differs from `value`. */
  onCommit: (value: string) => void;
}

export function TextField({ label, note, value, placeholder, onCommit }: TextFieldProps) {
  const [draft, setDraft] = useState(value);
  // a new value from elsewhere (an agent, undo) replaces what the field shows
  useEffect(() => setDraft(value), [value]);
  const commit = () => {
    const next = draft.trim();
    if (next !== value) onCommit(next);
    setDraft(next);
  };
  return (
    <AriaTextField
      className="lg-field"
      value={draft}
      onChange={setDraft}
      onBlur={commit}
      onKeyDown={(e) => {
        if (e.key === 'Enter') commit();
        if (e.key === 'Escape') setDraft(value);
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
