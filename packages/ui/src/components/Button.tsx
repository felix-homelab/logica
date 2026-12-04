// Buttons, on React Aria's Button: keyboard, focus ring and press behaviour come from there, the
// look from the tokens (components.css).
import type { ReactNode } from 'react';
import { Button as AriaButton, Tooltip, TooltipTrigger } from 'react-aria-components';
import { Icon, type IconName } from './Icon';

export interface ButtonProps {
  children: ReactNode;
  /** `primary` is the one main action of a view; `quiet` has no outline until hovered. */
  variant?: 'default' | 'primary' | 'quiet';
  size?: 'sm' | 'md';
  icon?: IconName;
  /** The accessible name, when the text alone ("Add") does not say what is acted on. */
  label?: string;
  /** A toggle that is on (a panel that is open). */
  isSelected?: boolean;
  isDisabled?: boolean;
  onPress?: () => void;
}

export function Button({ children, variant = 'default', size = 'md', icon, label, isSelected, isDisabled, onPress }: ButtonProps) {
  return (
    <AriaButton
      className="lg-button"
      data-variant={variant}
      data-size={size}
      {...(label === undefined ? {} : { 'aria-label': label })}
      {...(isSelected === undefined ? {} : { 'aria-pressed': isSelected })}
      {...(isDisabled === undefined ? {} : { isDisabled })}
      {...(onPress ? { onPress } : {})}
    >
      {icon && <Icon name={icon} />}
      {children}
    </AriaButton>
  );
}

export interface IconButtonProps {
  /** What the button does, as its accessible name and its tooltip. */
  label: string;
  icon: IconName;
  /** Keys shown after the label in the tooltip, such as ["Ctrl", "O"]. */
  shortcut?: string[];
  /** A toggle that is on (a panel that is open). */
  isSelected?: boolean;
  isDisabled?: boolean;
  onPress?: () => void;
  /** Where the tooltip goes. */
  placement?: 'top' | 'bottom' | 'left' | 'right';
  children?: ReactNode;
}

export function IconButton({ label, icon, shortcut, isSelected, isDisabled, onPress, placement = 'bottom', children }: IconButtonProps) {
  return (
    <TooltipTrigger delay={400}>
      <AriaButton
        className="lg-icon-button"
        aria-label={label}
        {...(isSelected === undefined ? {} : { 'aria-pressed': isSelected })}
        {...(isDisabled === undefined ? {} : { isDisabled })}
        {...(onPress ? { onPress } : {})}
      >
        <Icon name={icon} size={18} />
        {children}
      </AriaButton>
      <Tooltip className="lg-tooltip" placement={placement} offset={6}>
        {label}
        {shortcut && <kbd>{shortcut.join(' ')}</kbd>}
      </Tooltip>
    </TooltipTrigger>
  );
}
