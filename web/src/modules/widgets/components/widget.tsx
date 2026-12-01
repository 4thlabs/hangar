import { cn } from "cn";
import { ExternalLinkIcon } from "lucide-react";
import { Children, Fragment, type ComponentProps, type ReactNode } from "react";
import { compactRelativeTime, relativeTime } from "#libs/format";
import { useFadeInLine, useFadeInPart } from "#modules/common/components/pending.tsx";
import { Card, CardContent, CardDescription, CardFooter, CardHeader, CardTitle } from "#modules/common/ui/card.tsx";
import type { WidgetIcon } from "#modules/widgets/helpers/widget-appearance.ts";
import { formatInteger } from "#modules/widgets/helpers/widget-format.ts";
import { WidgetIconImage } from "./widget-icon.tsx";

export function WidgetCard({ className, ...props }: ComponentProps<typeof Card>) {
  return <Card className={cn("w-full gap-3 bg-background pt-0", className)} {...props} />;
}

type WidgetHeaderProps = Omit<ComponentProps<typeof CardHeader>, "title"> & {
  bordered?: boolean;
  description?: ReactNode;
  /** Where the title links to: the service's page. */
  href?: string | null | undefined;
  icon: WidgetIcon;
  title: string;
};

export function WidgetHeader({
  bordered = false,
  className,
  description,
  href,
  icon,
  title,
  ...props
}: WidgetHeaderProps) {
  // What the read adds to the header its fallback showed: the link's icon fades in, and the line's colour, its place
  // kept by the fallback in a transparent colour.
  const fade = useFadeInPart();
  const line = useFadeInLine();
  const hasLine = Boolean(description) || bordered;

  const titleContent = (
    <>
      <WidgetIconImage icon={icon} />
      {title.toUpperCase()}
      {href && <ExternalLinkIcon aria-hidden="true" className={cn("size-3.5", fade)} />}
    </>
  );

  return (
    <CardHeader
      className={cn("pt-3 [.border-b]:pb-3", description && "gap-0", hasLine && cn("border-b", line), className)}
      {...props}
    >
      <CardTitle className="inline-flex items-center gap-1.5 text-sm tracking-wide">
        {href ? (
          <a href={href} target="_blank" rel="noreferrer" className="inline-flex items-center gap-1.5 hover:underline">
            {titleContent}
          </a>
        ) : (
          titleContent
        )}
      </CardTitle>
      {description && <WidgetDescription>{description}</WidgetDescription>}
    </CardHeader>
  );
}

/** What the header says of the data, below the title: faded in with the content. */
function WidgetDescription({ children }: { children: ReactNode }) {
  const fade = useFadeInPart();

  return (
    <CardDescription className={cn("flex flex-wrap items-center gap-x-2 gap-y-1", fade)}>{children}</CardDescription>
  );
}

/** Its children in a line, a dot between each two. */
export function WidgetMetadata({ children }: { children: ReactNode }) {
  const items = Children.toArray(children);

  return items.map((item, index) => (
    <Fragment key={index}>
      {index > 0 && <span aria-hidden="true">·</span>}
      {item}
    </Fragment>
  ));
}

/** The body of the card: faded in as it mounts, while its frame and title stay (`QueryRegion`'s `parts`). */
export function WidgetContent({ className, ...props }: ComponentProps<typeof CardContent>) {
  const fade = useFadeInPart();

  return <CardContent className={cn(className, fade)} {...props} />;
}

export function WidgetMetricGrid({ className, ...props }: ComponentProps<"dl">) {
  return <dl className={cn("grid grid-cols-2 gap-4 @2xl:grid-cols-4", className)} {...props} />;
}

type WidgetMetricProps = Omit<ComponentProps<"div">, "title"> & {
  detail?: ReactNode;
  label: ReactNode;
  tone?: "default" | "destructive";
  /** A number is formatted here, so that no caller has to remember to. */
  value: ReactNode;
};

export function WidgetMetric({ className, detail, label, tone = "default", value, ...props }: WidgetMetricProps) {
  return (
    <div className={cn("flex min-w-0 flex-col gap-0", className)} {...props}>
      <dt className="text-xs font-medium uppercase leading-tight tracking-wide text-muted-foreground">{label}</dt>
      <dd
        className={cn(
          "text-2xl font-semibold leading-tight tabular-nums text-primary",
          tone === "destructive" && "text-destructive",
        )}
      >
        {typeof value === "number" ? formatInteger(value) : value}
      </dd>
      {detail && <dd className="truncate text-xs leading-tight text-muted-foreground">{detail}</dd>}
    </div>
  );
}

type WidgetListProps = ComponentProps<"ul"> & {
  /** What to say instead of an empty list; without it, the empty `<ul>`. */
  empty?: ReactNode;
};

export function WidgetList({ children, className, empty, ...props }: WidgetListProps) {
  if (empty !== undefined && Children.count(children) === 0) {
    return <WidgetEmptyState>{empty}</WidgetEmptyState>;
  }

  return (
    <ul className={cn("flex flex-col gap-3", className)} {...props}>
      {children}
    </ul>
  );
}

type WidgetListItemProps = ComponentProps<"li"> & {
  media?: ReactNode;
  trailing?: ReactNode;
};

export function WidgetListItem({ children, className, media, trailing, ...props }: WidgetListItemProps) {
  return (
    <li className={cn("flex min-w-0 items-center gap-2", className)} {...props}>
      {media}
      <div className="min-w-0 grow">{children}</div>
      {trailing}
    </li>
  );
}

type WidgetTimeProps = {
  /** When it happened, or is due, in milliseconds: a moment ahead reads `in 22 hours`. */
  at: number;
  /** The moment it is written from, the card's `useNow()`: one clock per card, not one per row. */
  now: number;
  /** `compact` writes `18h` rather than `18 hours ago`, for a row that has other things to say. */
  variant?: "long" | "compact";
};

/** A moment, as every widget's trailing column writes one. */
export function WidgetTime({ at, now, variant = "long" }: WidgetTimeProps) {
  const text = variant === "compact" ? compactRelativeTime(at, now) : relativeTime(at, now);
  const isTime = Number.isFinite(at);

  return (
    <time
      {...(isTime ? { dateTime: new Date(at).toISOString() } : {})}
      className="shrink-0 text-xs text-muted-foreground"
    >
      {text}
    </time>
  );
}

export function WidgetEmptyState({ className, ...props }: ComponentProps<"p">) {
  return <p className={cn("text-muted-foreground", className)} {...props} />;
}

type WidgetFooterProps = Omit<ComponentProps<typeof CardFooter>, "title"> & {
  title?: string;
};

/** The foot of the card: faded in with its content. */
export function WidgetFooter({ children, className, title, ...props }: WidgetFooterProps) {
  const fade = useFadeInPart();

  return (
    <CardFooter className={cn("flex-col items-start gap-2", className, fade)} {...props}>
      {title && <p className="text-xs font-medium uppercase tracking-wide text-muted-foreground">{title}</p>}
      {children}
    </CardFooter>
  );
}
