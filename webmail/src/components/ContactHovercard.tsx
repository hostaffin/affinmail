import React, { useState, useRef } from 'react';
import {
  Mail,
  MessageSquare,
  Video,
  Calendar,
  Copy,
  Check,
  Building2,
  Phone,
  BadgeCheck,
} from 'lucide-react';
import { Contact, findContactByEmail } from '../lib/collab';

interface ContactHovercardProps {
  senderName: string;
  senderEmail: string;
  domain?: string;
  onComposeTo?: (email: string) => void;
  children: React.ReactNode;
  position?: 'bottom' | 'top';
}

export const ContactHovercard: React.FC<ContactHovercardProps> = ({
  senderName,
  senderEmail,
  domain,
  onComposeTo,
  children,
  position = 'bottom',
}) => {
  const [isOpen, setIsOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const [contact, setContact] = useState<Contact | null>(null);
  const timeoutRef = useRef<NodeJS.Timeout | null>(null);

  const handleMouseEnter = () => {
    if (timeoutRef.current) clearTimeout(timeoutRef.current);
    timeoutRef.current = setTimeout(() => {
      setIsOpen(true);
      findContactByEmail(senderEmail)
        .then(setContact)
        .catch(() => setContact(null));
    }, 280); // Gmail-like slight delay so moving mouse quickly across rows doesn't flash cards
  };

  const handleMouseLeave = () => {
    if (timeoutRef.current) clearTimeout(timeoutRef.current);
    timeoutRef.current = setTimeout(() => {
      setIsOpen(false);
    }, 200);
  };

  const handleCopyEmail = (e: React.MouseEvent) => {
    e.stopPropagation();
    navigator.clipboard.writeText(senderEmail);
    setCopied(true);
    setTimeout(() => setCopied(false), 2000);
  };

  const derivedDomain = domain || senderEmail.split('@')[1] || 'domain.com';


  return (
    <div
      className="relative inline-block"
      onMouseEnter={handleMouseEnter}
      onMouseLeave={handleMouseLeave}
    >
      {/* Trigger element (e.g. sender name or avatar) */}
      <div className="cursor-pointer">{children}</div>

      {/* Floating Gmail Contact Profile Card: hover-only chrome, so phones skip it */}
      {isOpen && (
        <div
          onClick={(e) => e.stopPropagation()}
          className={`hidden md:block absolute left-0 z-50 w-72 sm:w-80 bg-[var(--surface)] dark:bg-[var(--surface)] rounded-xl shadow-gmail-modal border border-[var(--border)] dark:border-[var(--border)] p-4 text-[var(--text)] dark:text-[var(--text)] select-text ${
            position === 'top' ? 'bottom-full mb-2' : 'top-full mt-2'
          }`}
        >
          {/* Top Section: Avatar & Name */}
          <div className="flex items-start gap-3 pb-3 border-b border-[var(--border)] dark:border-[var(--border)]">
            <div
              className="w-12 h-12 rounded-full bg-[var(--primary)] dark:bg-[var(--accent)] text-white dark:text-[var(--primary-text)] font-medium flex items-center justify-center text-lg shrink-0"
            >
              {senderName.charAt(0).toUpperCase()}
            </div>
            <div className="min-w-0 flex-1">
              <h4 className="font-medium text-sm text-[var(--text)] dark:text-[var(--text)] truncate leading-tight">
                {senderName}
              </h4>
              <div className="flex items-center gap-1.5">
                <span className="text-xs text-[var(--text-secondary)] dark:text-[var(--text-muted)] truncate font-normal">
                  {senderEmail}
                </span>
                <button
                  onClick={handleCopyEmail}
                  className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full text-[var(--text-muted)] hover:text-[var(--text)] dark:hover:text-[var(--text)] transition-colors shrink-0"
                  title="Copy email address" aria-label="Copy email address"
                >
                  {copied ? (
                    <Check aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5] text-[var(--success-text)] dark:text-[var(--success)]" />
                  ) : (
                    <Copy aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                  )}
                </button>
              </div>

              {/* Organization / Domain Badge */}
              <div className="mt-1 flex flex-wrap items-center gap-1.5">
                <span className="text-xs px-2 py-0.5 rounded bg-[var(--accent-soft)] dark:bg-[var(--surface-muted)] text-[var(--text-secondary)] dark:text-[var(--text-secondary)] border border-[var(--border)] dark:border-[var(--border)] font-mono">
                  {contact?.organization || derivedDomain}
                </span>
                {contact && (
                  <span className="text-xs text-[var(--success-text)] dark:text-[var(--success)] flex items-center gap-1">
                    <BadgeCheck aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
                    Saved contact
                  </span>
                )}
              </div>
            </div>
          </div>

          {/* Saved contact details: only what the address book actually holds */}
          {contact && (contact.title || contact.phones.length > 0) && (
            <div className="py-2.5 px-1 border-b border-[var(--border)] dark:border-[var(--border)] space-y-1 text-xs text-[var(--text-secondary)] dark:text-[var(--text-secondary)]">
              {contact.title && (
                <div className="flex items-center gap-1.5">
                  <Building2 className="w-3.5 h-3.5" />
                  <span className="truncate">{contact.title}</span>
                </div>
              )}
              {contact.phones.map((phone) => (
                <div key={phone} className="flex items-center gap-1.5">
                  <Phone aria-hidden="true" className="w-3.5 h-3.5" />
                  <span className="truncate">{phone}</span>
                </div>
              ))}
            </div>
          )}

          {/* Bottom Section: Gmail Quick Action Buttons */}
          <div className="pt-3 flex items-center justify-between gap-2">
            <button
              onClick={() => {
                onComposeTo?.(senderEmail);
                setIsOpen(false);
              }}
              className="flex-1 flex items-center justify-center gap-1.5 h-8 px-3 rounded-lg bg-[var(--primary)] hover:bg-[var(--primary-hover)] text-[var(--primary-text)] text-[13px] font-medium transition-colors"
              title="Send email" aria-label="Send email"
            >
              <Mail aria-hidden="true" className="w-3.5 h-3.5 stroke-[1.5]" />
              <span>Send message</span>
            </button>

            <div className="flex items-center gap-1">
              <button
                onClick={() => setIsOpen(false)}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
                title="Start video meeting" aria-label="Start video meeting"
              >
                <Video aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              <button
                onClick={() => setIsOpen(false)}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
                title="Schedule event" aria-label="Schedule event"
              >
                <Calendar aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>

              <button
                onClick={() => setIsOpen(false)}
                className="h-10 w-10 min-h-10 md:h-8 md:w-8 md:min-h-8 flex items-center justify-center text-[var(--text-secondary)] dark:text-[var(--text-secondary)] hover:bg-[var(--accent-soft)] dark:hover:bg-[var(--surface-muted)] rounded-full transition-colors"
                title="Open chat" aria-label="Open chat"
              >
                <MessageSquare aria-hidden="true" className="w-4 h-4 stroke-[1.5]" />
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
