---
"@predicta-markets/openui-geo": minor
---

Add the `TimeSlider` control. It steps through a dataset's periods (years, or ISO dates) and sets the period on every vector layer bound to that dataset. Observed periods draw solid and projected periods dashed, with a "Projected" tag. Stepping filters the layers locally: no request per step beyond one brief read per dataset, and no model call. The new `dataset`, `periodField`, `autoplay`, `step` and `initial` props are all optional except `dataset`, so the change is additive.
