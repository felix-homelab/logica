// More controls on React Aria: a drop-down choice, a slider, a small toggle (a chip), a
// question that must be answered before something happens, and a dialog for a task that takes a
// while, with its progress bar.
import type { ReactNode } from 'react';
import {
  Button as AriaButton,
  Tooltip,
  TooltipTrigger,
  ComboBox,
  Dialog,
  Heading,
  I18nProvider,
  Input,
  Label,
  ListBox,
  ListBoxItem,
  Modal,
  ModalOverlay,
  Popover,
  ProgressBar as AriaProgressBar,
  Select as AriaSelect,
  SelectValue,
  Slider as AriaSlider,
  SliderThumb,
  SliderTrack,
  ToggleButton,
} from 'react-aria-components';
import { Button } from './Button';
import { Icon } from './Icon';

/**
 * Numbers and dates in the components are written the English way, like the rest of Logica's
 * text, whatever the system's language: "1,000.5", not "1.000,5".
 */
export function EnglishNumbers({ children }: { children: ReactNode }) {
  return <I18nProvider locale="en-US">{children}</I18nProvider>;
}

export interface SelectProps<T extends string | number> {
  /** The accessible name; shown above the control unless `hideLabel`. */
  label: string;
  hideLabel?: boolean;
  value: T | null;
  options: { value: T; label: string; isDisabled?: boolean }[];
  placeholder?: string;
  isDisabled?: boolean;
  onChange: (value: T) => void;
}

/** One of many options, in a list that opens. */
export function Select<T extends string | number>({ label, hideLabel, value, options, placeholder, isDisabled, onChange }: SelectProps<T>) {
  return (
    <AriaSelect
      className="lg-select"
      {...(hideLabel ? { 'aria-label': label } : {})}
      selectedKey={value}
      {...(placeholder ? { placeholder } : {})}
      {...(isDisabled === undefined ? {} : { isDisabled })}
      disabledKeys={options.filter((o) => o.isDisabled).map((o) => o.value)}
      onSelectionChange={(key) => {
        const picked = options.find((o) => o.value === key);
        if (picked) onChange(picked.value);
      }}
    >
      {!hideLabel && <Label className="lg-label">{label}</Label>}
      <AriaButton className="lg-select__button">
        <SelectValue className="lg-select__value" />
        <Icon name="chevronDown" size={14} />
      </AriaButton>
      <Popover className="lg-popover" offset={4}>
        <ListBox className="lg-listbox">
          {options.map((o) => (
            <ListBoxItem key={o.value} id={o.value} className="lg-listbox__item" textValue={o.label}>
              {o.label}
            </ListBoxItem>
          ))}
        </ListBox>
      </Popover>
    </AriaSelect>
  );
}

export interface SearchSelectProps<T extends string | number> {
  label: string;
  value: T | null;
  /** `note` is shown after the label; `keywords` are other words the option is found by. */
  options: { value: T; label: string; note?: string; keywords?: string }[];
  placeholder?: string;
  /** What the list says when nothing fits what was typed. */
  empty?: string;
  isDisabled?: boolean;
  onChange: (value: T) => void;
}

/** One of many options, found by typing a part of its name: for lists too long to read through. */
export function SearchSelect<T extends string | number>({ label, value, options, placeholder, empty, isDisabled, onChange }: SearchSelectProps<T>) {
  const words = new Map(options.map((o) => [o.label, `${o.label} ${o.note ?? ''} ${o.keywords ?? ''}`.toLowerCase()]));
  return (
    <ComboBox
      className="lg-select lg-combo"
      selectedKey={value}
      menuTrigger="focus"
      allowsEmptyCollection
      {...(isDisabled === undefined ? {} : { isDisabled })}
      // every word typed is somewhere in the option's name, note or keywords
      defaultFilter={(text, typed) =>
        typed
          .toLowerCase()
          .split(/\s+/)
          .every((w) => (words.get(text) ?? text.toLowerCase()).includes(w))
      }
      onSelectionChange={(key) => {
        const picked = options.find((o) => o.value === key);
        if (picked) onChange(picked.value);
      }}
    >
      <Label className="lg-label">{label}</Label>
      <div className="lg-combo__field">
        <Input className="lg-combo__input" {...(placeholder ? { placeholder } : {})} />
        <AriaButton className="lg-combo__button">
          <Icon name="chevronDown" size={14} />
        </AriaButton>
      </div>
      <Popover className="lg-popover" offset={4}>
        <ListBox className="lg-listbox" renderEmptyState={() => <div className="lg-listbox__empty">{empty ?? 'Nothing with that name.'}</div>}>
          {options.map((o) => (
            <ListBoxItem key={o.value} id={o.value} className="lg-listbox__item" textValue={o.label}>
              {o.label}
              {o.note && <span className="lg-listbox__note">{o.note}</span>}
            </ListBoxItem>
          ))}
        </ListBox>
      </Popover>
    </ComboBox>
  );
}

export interface SliderProps {
  label: string;
  value: number;
  min: number;
  max: number;
  step?: number;
  /** The value as text, next to the label ("12 %"). */
  format?: (value: number) => string;
  onChange: (value: number) => void;
}

export function Slider({ label, value, min, max, step = 1, format, onChange }: SliderProps) {
  return (
    <AriaSlider className="lg-slider" value={value} minValue={min} maxValue={max} step={step} onChange={(v) => onChange(v as number)}>
      <span className="lg-slider__head">
        <Label className="lg-label">{label}</Label>
        <span className="lg-slider__value">{format ? format(value) : value}</span>
      </span>
      <SliderTrack className="lg-slider__track">
        <SliderThumb className="lg-slider__thumb" />
      </SliderTrack>
    </AriaSlider>
  );
}

export interface ChipProps {
  children: ReactNode;
  /** The accessible name, when the visible text is too short to say what is toggled. */
  label?: string;
  /** Said on hover and keyboard focus, for what a mark on the chip means. */
  tooltip?: string;
  isSelected: boolean;
  onChange: (isSelected: boolean) => void;
}

/** A small toggle, for one of many things that are on or off (a channel). */
export function Chip({ children, label, tooltip, isSelected, onChange }: ChipProps) {
  // the trigger is there with and without a tooltip, so that the chip keeps the focus when one goes
  return (
    <TooltipTrigger delay={400} isDisabled={!tooltip}>
      <ToggleButton className="lg-chip" isSelected={isSelected} onChange={onChange} {...(label ? { 'aria-label': label } : {})}>
        {children}
      </ToggleButton>
      <Tooltip className="lg-tooltip" offset={6}>
        {tooltip}
      </Tooltip>
    </TooltipTrigger>
  );
}

export interface ConfirmProps {
  isOpen: boolean;
  title: string;
  /** What happens, and what to check first. */
  children: ReactNode;
  /** The button that goes ahead, and the one that does not; both say what they do. */
  confirmLabel: string;
  cancelLabel: string;
  onConfirm: () => void;
  onCancel: () => void;
}

/** A question the person answers before something that cannot be taken back lightly. */
export function Confirm({ isOpen, title, children, confirmLabel, cancelLabel, onConfirm, onCancel }: ConfirmProps) {
  return (
    <ModalOverlay className="lg-overlay" isOpen={isOpen} isDismissable onOpenChange={(open) => !open && onCancel()}>
      <Modal className="lg-modal">
        <Dialog className="lg-dialog" role="alertdialog">
          <Heading slot="title" className="lg-dialog__title">
            {title}
          </Heading>
          <div className="lg-dialog__body">{children}</div>
          <div className="lg-dialog__foot">
            <Button onPress={onCancel}>{cancelLabel}</Button>
            <Button variant="primary" onPress={onConfirm}>
              {confirmLabel}
            </Button>
          </div>
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}

export interface ProgressProps {
  /** What is being done; read out with the value. */
  label: string;
  /** From 0 to 1. */
  value: number;
}

/** How far something is, as a bar with its percentage. */
export function Progress({ label, value }: ProgressProps) {
  const percent = Math.round(Math.min(1, Math.max(0, value)) * 100);
  return (
    <AriaProgressBar className="lg-progress" value={percent}>
      <Label className="lg-progress__label">{label}</Label>
      <span className="lg-progress__value">{percent} %</span>
      <div className="lg-progress__track">
        <div className="lg-progress__fill" style={{ width: `${percent}%` }} />
      </div>
    </AriaProgressBar>
  );
}

export interface TaskDialogProps {
  isOpen: boolean;
  title: string;
  children: ReactNode;
  /** The buttons, the one that goes ahead last. */
  actions: ReactNode;
  /** While the task runs it cannot be closed: not by Escape, not by a click beside it. */
  locked?: boolean;
  onClose: () => void;
}

/** A dialog for a task in steps: what will happen, how far it is, how it ended. */
export function TaskDialog({ isOpen, title, children, actions, locked = false, onClose }: TaskDialogProps) {
  return (
    <ModalOverlay
      className="lg-overlay"
      isOpen={isOpen}
      isDismissable={!locked}
      isKeyboardDismissDisabled={locked}
      onOpenChange={(open) => !open && !locked && onClose()}
    >
      <Modal className="lg-modal lg-modal--wide">
        <Dialog className="lg-dialog">
          <Heading slot="title" className="lg-dialog__title">
            {title}
          </Heading>
          {/* it can scroll in a low window, so the keys must reach it */}
          <div className="lg-dialog__body lg-dialog__body--scroll" tabIndex={0}>
            {children}
          </div>
          <div className="lg-dialog__foot">{actions}</div>
        </Dialog>
      </Modal>
    </ModalOverlay>
  );
}
