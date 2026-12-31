// Form controls, on React Aria: a switch with its explanation, a tick box, a choice of a few options, and a
// number field. Each takes a value and reports a change; none keeps state of its own.
import { useId } from 'react';
import { Checkbox as AriaCheckbox, Input, Label, NumberField as AriaNumberField, Radio, RadioGroup, Switch as AriaSwitch, Text } from 'react-aria-components';

export interface SwitchProps {
  label: string;
  /** What switching it on does, under the label. */
  note?: string;
  value: boolean;
  onChange: (value: boolean) => void;
}

export function Switch({ label, note, value, onChange }: SwitchProps) {
  const noteId = useId();
  return (
    <div className="lg-switch-row">
      <AriaSwitch
        className="lg-switch"
        isSelected={value}
        onChange={onChange}
        aria-label={label}
        {...(note ? { 'aria-describedby': noteId } : {})}
      >
        <span className="lg-switch__track" />
        <span className="lg-switch__text">
          <b>{label}</b>
        </span>
      </AriaSwitch>
      {note && (
        <span id={noteId} className="lg-note lg-switch__note">
          {note}
        </span>
      )}
    </div>
  );
}

export interface CheckboxProps {
  /** What the person says by ticking it, as a sentence. */
  label: string;
  value: boolean;
  onChange: (value: boolean) => void;
}

/** A tick for something the person agrees to before a button works; a setting is a `Switch`. */
export function Checkbox({ label, value, onChange }: CheckboxProps) {
  return (
    <AriaCheckbox className="lg-check" isSelected={value} onChange={onChange}>
      <span className="lg-check__box" aria-hidden="true" />
      <span>{label}</span>
    </AriaCheckbox>
  );
}

export interface ChoiceProps<T extends string> {
  label: string;
  value: T;
  options: { value: T; label: string }[];
  onChange: (value: T) => void;
}

/** One of a few options, all visible (radio buttons). */
export function Choice<T extends string>({ label, value, options, onChange }: ChoiceProps<T>) {
  return (
    <RadioGroup className="lg-choice" orientation="horizontal" value={value} onChange={(v) => onChange(v as T)}>
      <Label className="lg-label">{label}</Label>
      <div className="lg-choice__options">
        {options.map((o) => (
          <Radio key={o.value} className="lg-choice__option" value={o.value}>
            {o.label}
          </Radio>
        ))}
      </div>
    </RadioGroup>
  );
}

export interface NumberFieldProps {
  label: string;
  note?: string;
  value: number;
  min?: number;
  max?: number;
  step?: number;
  onChange: (value: number) => void;
}

export function NumberField({ label, note, value, min, max, step, onChange }: NumberFieldProps) {
  return (
    <AriaNumberField
      className="lg-field"
      value={value}
      {...(min === undefined ? {} : { minValue: min })}
      {...(max === undefined ? {} : { maxValue: max })}
      {...(step === undefined ? {} : { step })}
      onChange={(v) => {
        // an emptied field reports NaN: there is nothing to save then
        if (Number.isFinite(v)) onChange(v);
      }}
    >
      <Label className="lg-label">{label}</Label>
      <Input className="lg-input" />
      {note && (
        <Text slot="description" className="lg-note">
          {note}
        </Text>
      )}
    </AriaNumberField>
  );
}
