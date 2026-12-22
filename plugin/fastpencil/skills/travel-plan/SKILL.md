---
name: travel-plan
description: Research and plan a trip and lay it out on a FastPencil canvas as days, travel times, costs and bookings to make. Use for itineraries, trip planning, offsites or comparing destinations.
---

# Travel plan board

A plan must survive contact with reality: **opening hours, transfer times and a budget that adds up**. Read [fastpencil](../fastpencil/SKILL.md) for the CLI.

## Ask, then research

Needed: dates, origin, travelers, total budget and currency, pace, must-dos and constraints (mobility, diet, children). Assume the rest and say so.

Check official sources for entry requirements, opening days, transport timetables and seasonal closures. Record URL and date checked. Prices are "seen on <date>", never guaranteed. Visa and health rules come from official government pages and the user confirms them.

## Canvas layout

```text
Lisbon · 3 days · 2 people · budget EUR 900                 checked 2026-01-15
| Day 1 · Fri 6 Mar   | Day 2 · Sat 7 Mar  | Day 3 · Sun 8 Mar |
| 10:00 Land          | ...                |                   |
|   ↓ metro 40 min    |                    |                   |
| 12:00 Check in      |                    |                   |
| Plan B if rain: ... |                    |                   |
| Day total EUR 140   |                    |                   |
Budget: flights + stay + food + local + activities + 10% buffer = total
To book, in order: ... (who, by when, link)
```

One column per day, 320 wide; transfers get their own lines.

```bash
fastpencil -f trip.fig edit - <<'EOF'
new frame "Lisbon" in "Page 1" x=0 y=0 w=1040 h=900 fill=#FFFFFF layout=column gap=20 padding=24;
new text "Header" in @1 w=992 text="Lisbon · 6–8 Mar · 2 people · budget EUR 900 · checked 2026-01-15" fontSize=24 fontWeight=600;
new frame "Days" in @1 w=992 h=640 layout=row gap=16;
new frame "Day 1" in @3 w=320 h=640 layout=column gap=8 padding=16 radius=12 fill=#F8FAFC;
new text "Date" in @4 w=288 text="Day 1 · Fri 6 Mar" fontSize=18 fontWeight=600;
new text "Arrive" in @4 w=288 text="10:00 Land at LIS" fontSize=14;
new text "Transfer" in @4 w=288 text="↓ metro, about 40 min, with bags" fontSize=13;
new text "Budget" in @1 w=992 text="Budget: stay + food + transport + activities + 10% buffer" fontSize=16
EOF
fastpencil -f trip.fig edit 'dup "Lisbon/Days/Day 1" name="Day 2"'
fastpencil -f trip.fig edit 'set "Lisbon/Days/Day 2/Date" text="Day 2 · Sat 7 Mar"'
fastpencil -f trip.fig shot "Lisbon" -o /tmp/trip.png
```

Rewrite every line of a duplicated day.

## Quality bar

- Each day works as written: opening hours fit, transfers are included, one unhurried meal, slack after arrivals.
- Totals are recomputed from the lines; exchange rate and date stated.
- Times are local, with time zones on flights.
- Every booking item has a link and its cancellation terms.

## Failure cases

- **Closed that day** or sold out: check the weekday, not just the hours; give a plan B.
- **Over budget**: show the gap and the cheapest trade; do not shrink the buffer silently.
- **Late arrival, early departure**: plan half as much on the first and last day.
- **Booking or paying**: never without explicit permission; keep passport and card data off the canvas.
