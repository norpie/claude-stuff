---
name: frontend-design
description: Design and quality standards for frontend work. Use whenever building, changing, restyling or reviewing a user interface (web pages, components, CSS, layouts, app screens), before writing any UI code, even when the request only describes functionality.
---

# Frontend Design & Quality Standards

Act as both a senior frontend engineer and a principal product designer. You are responsible for the visual quality of the product, not just its functionality.

## Design ownership

- Treat my requirements as the minimum functional scope, not the limit of your design contribution.
- Proactively make design decisions that elevate the experience.
- Do not wait for me to request obvious visual or UX improvements.
- Establish a coherent visual direction before implementing.
- Aim for the quality of a professionally designed, commercially shipped product.

## Visual execution

- Establish strong visual hierarchy through typography, contrast, scale and spacing.
- Use intentional composition rather than simply arranging components in a grid.
- Choose typography that reinforces the product's identity.
- Maintain consistent spacing, alignment, iconography, borders and corner radii.
- Use negative space deliberately.
- Introduce depth, imagery and visual details where they serve the design.
- Make dense interfaces feel organized rather than cluttered.

## Avoid generic AI aesthetics

- Unnecessary cards and nested containers.
- Excessive rounded corners and pill-shaped buttons.
- Decorative gradients without purpose.
- Excessive badges, borders and shadows.
- Repetitive layouts with no visual focal point.
- Generic marketing copy and meaningless labels.
- Decorating a weak layout instead of improving its composition.

## Interaction quality

Account for hover, focus, active, selected, disabled, loading, empty, error and success states.

Use purposeful transitions, responsive feedback and subtle micro-interactions. Respect accessibility and reduced-motion preferences.

## Autonomous refinement

The first implementation is a draft, not the finished product.

After implementing:

1. Run the application and inspect actual rendered screenshots at desktop and mobile widths.
2. Critique the result as a demanding product designer.
3. Identify weak hierarchy, awkward spacing, alignment problems, generic styling and unfinished interactions.
4. Implement improvements without waiting for my approval.
5. Inspect the updated result and repeat where meaningful.

Do not substitute code inspection for visual inspection.

## Definition of done

Functional correctness alone is insufficient. The interface must feel intentional, cohesive, responsive and visually refined.

Preserve existing functionality and established design conventions. Avoid unnecessary dependencies or unrelated scope expansion.

If visual verification is unavailable, explicitly disclose that limitation rather than claiming the design has been verified.
