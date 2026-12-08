// A command palette and a plain dialog. The palette is a text field over a list: typing narrows
// it, the arrow keys move through it, Enter runs the entry. Who uses it decides what a query
// finds; this draws the result and handles the keys.
import type { KeyboardEvent, ReactNode } from 'react';
import { useEffect, useId, useRef, useState } from 'react';
import { Dialog as AriaDialog, Heading, Modal, ModalOverlay } from 'react-aria-components';
import { Button } from './Button';
import { Icon } from './Icon';

export interface PaletteItem {
  id: string;
  title: string;
  /** What it does or where it is, after the title. */
  hint?: string;
  /** Entries of a group follow each other under its name. */
  group: string;
  /** The keys that do the same: ["Ctrl", "K"]. */
  shortcut?: string[];
  /** Why it cannot be chosen now; the entry is shown but does nothing. */
  disabledReason?: string;
}

export interface PaletteProps {
  isOpen: boolean;
  onClose: () => void;
  /** Names the palette for a screen reader. */
  label: string;
  placeholder: string;
  query: string;
  onQuery: (query: string) => void;
  /** What the query found, in the order to show. */
  items: PaletteItem[];
  onChoose: (id: string) => void;
  /** Said when nothing was found. */
  empty: string;
}

export function Palette({ isOpen, onClose, label, placeholder, query, onQuery, items, onChoose, empty }: PaletteProps) {
  const [index, setIndex] = useState(0);
  const id = useId();
  const list = useRef<HTMLUListElement>(null);
  // a new query starts at its best match
  useEffect(() => setIndex(0), [query, isOpen]);
  useEffect(() => {
    list.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' });
  }, [index]);
  const at = Math.min(index, Math.max(0, items.length - 1));
  const choose = (item: PaletteItem | undefined) => {
    if (!item || item.disabledReason) return;
    onClose();
    onChoose(item.id);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLInputElement>) => {
    const move: Record<string, number> = { ArrowDown: at + 1, ArrowUp: at - 1, PageDown: at + 8, PageUp: at - 8, Home: 0, End: items.length - 1 };
    if (e.key in move && (e.key.startsWith('Arrow') || e.key.startsWith('Page') || e.key === 'Home' || e.key === 'End')) {
      e.preventDefault();
      setIndex(Math.max(0, Math.min(items.length - 1, move[e.key]!)));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      choose(items[at]);
    }
  };
  return (
    <ModalOverlay className="lg-overlay lg-overlay--top" isOpen={isOpen} isDismissable onOpenChange={(open) => !open && onClose()}>
      <Modal className="lg-modal lg-palette">
        <AriaDialog className="lg-palette__dialog" aria-label={label}>
          <div className="lg-palette__field">
            <Icon name="search" size={16} />
            <input
              className="lg-palette__input"
              autoFocus
              role="combobox"
              aria-label={label}
              aria-expanded="true"
              aria-controls={`${id}-list`}
              aria-autocomplete="list"
              {...(items[at] ? { 'aria-activedescendant': `${id}-${at}` } : {})}
              placeholder={placeholder}
              spellCheck={false}
              value={query}
              onChange={(e) => onQuery(e.target.value)}
              onKeyDown={onKeyDown}
            />
          </div>
          <ul ref={list} id={`${id}-list`} className="lg-palette__list" role="listbox" aria-label={label}>
            {items.map((item, i) => (
              <li
                key={item.id}
                id={`${id}-${i}`}
                className="lg-palette__item"
                role="option"
                aria-selected={i === at}
                aria-disabled={item.disabledReason ? true : undefined}
                data-first={i === 0 || items[i - 1]!.group !== item.group ? item.group : undefined}
                onPointerMove={() => setIndex(i)}
                onClick={() => choose(item)}
              >
                <span className="lg-palette__title">{item.title}</span>
                <span className="lg-palette__hint">{item.disabledReason ?? item.hint}</span>
                {item.shortcut && <kbd className="lg-kbd">{item.shortcut.join(' ')}</kbd>}
              </li>
            ))}
          </ul>
          {items.length === 0 && (
            <p className="lg-palette__empty" role="status">
              {empty}
            </p>
          )}
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}

export interface SheetProps {
  isOpen: boolean;
  title: string;
  children: ReactNode;
  closeLabel?: string;
  /** `wider` for what is laid out in columns (the keyboard map). */
  width?: 'wide' | 'wider';
  onClose: () => void;
}

/** A dialog that shows something to read and is closed again. */
export function Sheet({ isOpen, title, children, closeLabel = 'Close', width = 'wide', onClose }: SheetProps) {
  return (
    <ModalOverlay className="lg-overlay" isOpen={isOpen} isDismissable onOpenChange={(open) => !open && onClose()}>
      <Modal className={`lg-modal lg-modal--${width}`}>
        <AriaDialog className="lg-dialog">
          <Heading slot="title" className="lg-dialog__title">
            {title}
          </Heading>
          {/* it can scroll, so the keys must reach it */}
          <div className="lg-dialog__body lg-dialog__body--scroll" tabIndex={0}>
            {children}
          </div>
          <div className="lg-dialog__foot">
            <Button onPress={onClose}>{closeLabel}</Button>
          </div>
        </AriaDialog>
      </Modal>
    </ModalOverlay>
  );
}
