import type { VariantProps } from "class-variance-authority"
import { cva } from "class-variance-authority"

export { default as Button } from "./Button.vue"

export const buttonVariants = cva(
  "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-md text-[13px] font-medium cursor-pointer transition-[background-color,border-color,color,opacity,transform] duration-150 active:scale-[0.97] disabled:pointer-events-none disabled:opacity-45 [&_svg]:pointer-events-none [&_svg:not([class*='size-'])]:size-4 shrink-0 [&_svg]:shrink-0 outline-none focus-visible:border-[var(--selection-border-amber)] focus-visible:ring-[var(--selection-soft)] focus-visible:ring-[2px] aria-invalid:ring-destructive/20 aria-invalid:border-destructive",
  {
    variants: {
      variant: {
        default:
          "bg-[var(--primary)] text-[var(--primary-foreground)] hover:bg-[var(--primary-hover)] font-semibold",
        destructive:
          "bg-destructive text-destructive-foreground hover:brightness-110 font-semibold",
        outline:
          "border border-[var(--border-strong)] bg-[var(--surface-subtle)] text-foreground hover:bg-[var(--surface-hover)]",
        secondary:
          "bg-[var(--surface-subtle)] text-foreground hover:bg-[var(--surface-hover)]",
        ghost:
          "text-muted-foreground hover:bg-[var(--surface-hover)] hover:text-foreground",
        link: "text-[var(--selection-accent)] underline-offset-4 hover:underline",
      },
      size: {
        default: "h-9 px-4 py-1.5 has-[>svg]:px-3.5",
        sm: "h-8 rounded-md gap-1.5 px-3 has-[>svg]:px-2.5",
        lg: "h-10 rounded-md px-5 has-[>svg]:px-4",
        icon: "size-9",
        "icon-sm": "size-8",
        "icon-lg": "size-10",
      },
    },
    defaultVariants: {
      variant: "default",
      size: "default",
    },
  },
)
export type ButtonVariants = VariantProps<typeof buttonVariants>
