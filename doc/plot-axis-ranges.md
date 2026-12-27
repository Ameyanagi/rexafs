# Plot axis ranges

Available from **0.2.14**.

Right-click a two-dimensional plot and choose **Axis range…**. Enter a minimum
and maximum for each axis in its displayed units. Leave any field blank, or
type **Auto**, to retain an automatic endpoint. For example, set **Y minimum**
to `0` and leave **Y maximum** blank to keep a zero baseline as new data arrive.
Choose **Apply** to change the view, or **Cancel** to discard the edit.
Press **Enter** in an input field to apply the range. Use **Tab** or
**Shift-Tab** to move between fields and buttons. **Enter** or **Space**
activates the focused button. **Escape** discards the edit.

**All Auto** clears the four fields. Choose **Apply** to restore the plot's natural
range. **Reset axes to Auto** in the context menu restores it immediately.
Automatic bounds include the plot's usual padding and physical-domain defaults.
If a manual endpoint excludes all current data, the automatic endpoint expands
enough to keep a nonzero display range. Both numeric endpoints must be finite,
with the minimum below the maximum. Logarithmic axes require positive bounds.
Invalid entries leave the previous range in use and show an explanation.

Live and Series fit plots retain their limits while frames update. Different
fit parameters and derived expressions have separate ranges. The main Live
plot and its compact monitor share limits for the same displayed quantity.
Switching between k and R keeps the parameter trend limits. The comparison
curves have separate limits because the axes use different units.
If a frame arrives while the editor is open, Apply targets the current plot.
The application keeps a history of 128 plot ranges during the session. It
evicts the least recently used ranges first, protecting open plots and editors
even if their number exceeds 128. Project files omit these display preferences.
Ordinary pan and zoom remain available within a view.

Axis limits do not crop source arrays, change processing or fitting windows,
rerun a fit, or change parameter uncertainties. Image exports use the current
view; CSV exports retain the full exported data. The implementation is in
[`plot_ranges.rs`](../crates/rexafs-gui/src/plot_ranges.rs). Regression tests
cover independent automatic endpoints, changing data, invalid ranges, logarithmic
domains, reversed axes and an exact zero baseline on a narrow parameter trend.

## Reading a fit comparison

The [Series and Live plot builders](../crates/rexafs-gui/src/plotting.rs)
show the recorded fit space and k-weight. For simultaneous weights the caption
lists them all and identifies the one on display. When the displayed space
matches the fit space, shading marks the recorded fit interval. The adjoining
unshaded data provide context. For example, an R-space fit from 1 to 3 Å
shows the curve beyond 3 Å, but differences there do not contribute directly
to the residual. The R plot shows magnitude, while the
[fit calculation](../crates/rexafs/src/xafs/fitting/transform.rs) compares
both real and imaginary components. Neither k nor R plots depict a q-space
residual, so a q-space fit has no shaded interval in these views.

The larger marker identifies the selected frame or Live update. Its numerical
readout remains visible when error bars are hidden. Lighter bars on other
points represent the same [one standard error](series-fitting.md#error-bars).
Missing or unconverged fits leave gaps. An unavailable error estimate leaves
the point visible without a bar.
