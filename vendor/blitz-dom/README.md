# blitz-dom, changed for Ocelot

This is version 0.3.0-beta.8 of `blitz-dom`, the part of [Blitz](https://github.com/DioxusLabs/blitz)
that keeps the elements of a page, their styles and their boxes. It can be used under the terms of
[LICENSE-MIT](LICENSE-MIT) or [LICENSE-APACHE](LICENSE-APACHE), like the original. Two files in `assets`
come from Firefox: `default.css`, which is under the Mozilla Public License 2.0, and the font for the
markers of lists. They are unchanged.

What is different from the original:

- Tables have captions. The original left them out. `compute_table_layout` in `src/layout/table.rs`
  puts them above or below the rows, and `compute_layout_damage` in `src/layout/damage.rs` notices when
  they change sides.
- Everything in a table is shown. The original left out what is not in a cell, such as the picture in a
  `figure` with `display: table`. `collect_table_cells` in `src/layout/table.rs` now puts it into boxes
  of its own, as CSS asks for. `create_anonymous_box` in `src/layout/construct.rs` makes them.
- `resolve_layout_children` in `src/resolve.rs` makes boxes for the parts of a table that are not in a
  table anymore, for example after a script gave the table `display: block`.
- `node_to_paint_order` in `src/layout/paint_tree.rs` draws a box that floats and has a `position` in the
  order of the page. The original drew it over what the page puts on top of it, such as the labels of a
  map. Everything with a stacking context of its own counts as positioned there. In the original, the
  backgrounds of some buttons covered their labels.
- A box that is placed in the window, or in another box further out, belongs to the layers (`z-index`) that it is in
  on the page, see `layers_past_parent` in `src/layout/paint_tree.rs`. The original only looks at its own `z-index`,
  and hid many dialogs behind the shade that they are in.
- `sort_by_tree` in the same file draws such a box in the order of the page. The original draws it over everything with
  the same `z-index` in the same part of the page, so the background of a search form hid the buttons beside it.
- `stylesheet_request` in `src/net.rs` is public, so Ocelot can ask for stylesheets while their page is still arriving.
- `hover_on` in `src/document.rs` has the mouse on an element that Ocelot has found itself, because what is in a cell of
  the terminal is not always what is in the middle of it on the page.
- `ImageHandler::parse` in `src/net.rs` turns photos the way that the camera has noted. The original
  showed many photos from phones sideways.
- `src/moving.rs` finds out whether a picture file has several frames, and `RasterImageData` then keeps that file. The
  original only knows the first frame, so Ocelot could not play the others.
- `overflow_to_pass_on` in `src/resolve.rs` leaves out what a box cuts off when it works out how large the
  boxes around it are. In the original, pages with a code editor were hundreds of thousands of rows long.
- `resolve_transforms` in `src/resolve.rs` leaves out boxes that stay at one place of the window when it works out how
  large the page is, as CSS asks for. In the original, a sheet that waits below the window made short pages longer.
- Rows that are not in a table get one around them. In the original, the cells of a table with
  `display: block` did not line up. `wrap_rows_in_tables` in `src/layout/construct.rs` makes the tables,
  and `default_sheet` in `src/stylo/user_agent.rs` has their style.
- Scripts can ask where the rows, the columns and the groups of them are in a table. `place_bands` in
  `src/layout/table.rs` notes that after the layout. In the original, they were all at the corner of the page and had
  no size, so pages that wait until a row is on the screen never filled it. A `<table>` is also the `offsetParent` of
  what is in it, as in other browsers.
- `ColumnCursor` in `src/layout/table.rs` counts the rows of a cell with `rowspan` right. In the original,
  the rows after the first one could be in the wrong columns.
- A cell or `<col>` with a percentage as its width gets that much of the table, if the table says how wide it is. In the
  original, only tables with `table-layout: fixed` did that. It is never narrower than its longest word, because pages
  ask for 1% if a column should only be as wide as it has to. See `share` in `src/layout/table.rs`.
- `Parts` in `src/layout/table.rs` puts a table that is too wide into parts below each other, like on
  paper. The attribute `ocelot-parts` says how, and `src/mutator.rs` notices when it changes. Cells that
  are in more than one part have `SpecialElementData::CopyOf` in `src/node/element.rs`, and Ocelot draws
  them again there.
- `stop_waiting_for_critical_resources` in `src/document.rs` ends the time in which nothing is laid out
  because stylesheets are missing. The original also waits for those that scripts add later, and until
  then everything is 0 pixels wide for scripts. Other browsers only wait for the ones of the page itself.
- `update_base_url` in `src/document.rs` follows the `<base>` of a page, which says what its addresses are
  relative to. The original looked for the stylesheets and pictures of such pages in the wrong places.
- The stylesheets of a page also change the pictures in it. The original only gave usvg, which draws them,
  the attributes of an inline `<svg>` and the `<style>` elements in it, so the lines of many charts were
  black areas, and hidden labels were shown. `write_declarations` in `src/node/svg_style.rs` adds the rest.
  It also takes out what the box on the page already has, because `opacity` in a `style` attribute counted twice.
- HTML in a `<foreignObject>` is written as text into the picture, because usvg leaves it out. Many diagrams
  have their labels there. `write_foreign_texts` in `src/node/svg_foreign.rs` does this, unless the picture
  has another text for programs that do not know HTML.
- Inline `<svg>`s can show symbols from elsewhere: of another `<svg>` on the page, or of a file from the same
  site. Many sites have all their icons there, and the original left these empty. `src/node/svg_borrowed.rs`
  adds what is missing to the source for usvg, and draws the picture again when a symbol arrives later.
- An inline `<svg>` without a size of its own can be read again for the place that it gets, with `svg_in` in
  `src/document.rs`. Before, it was stretched.
- `SvgImageData::zoom` in `src/node/svg.rs` makes an `<img>` larger than its file says. Ocelot decides how
  much with `svg_zoom` in `DocumentConfig`, so that the words in badges have room.
- A `<video>` loads the picture in its `poster` like an `<img>` the one in its `src`. `image_source_attr` in
  `src/node/element.rs` and three places in `src/mutator.rs` do this. The original shows nothing.
- `svg_matrix`, `svg_text_lines` and `view_transform` tell scripts where the parts of a picture are.
- A text can have another one that is laid out instead of it, until a script changes the text. Ocelot shows
  formulas like this where scripts have to find the TeX. `stand_in` in `src/node/node.rs` holds it, and
  `set_stand_in` in `src/mutator.rs` sets it.
- A `<style>` only has an effect while it is part of the page. `flush` in `src/mutator.rs` makes sure of
  that. The original also uses those in templates, and those that a script has made but not added.
- A page that has changed looks like a new one with the same content. The original left some boxes as they
  were, or gave them wrong places:
  - `compute_block_child_layout` in `src/layout/mod.rs` only caches boxes without floating boxes beside or
    in them. The lines beside a box that was gone kept their place.
  - `compute_layout_damage` in `src/layout/damage.rs` also notices new values of `text-wrap-mode`,
    `vertical-align`, `border-spacing` and `table-layout`, and of `overflow` in tables.
  - `round_layout_inner` in `src/layout/round.rs` marks boxes that have moved, and `resolve_transforms` in
    `src/resolve.rs` works out again how far the page reaches there. Pages stayed as long as before.
  - `flush_pseudo_elements` in `src/layout/construct.rs` leaves `::before` and `::after` alone if they are the
    same. Their texts disappeared when something else changed. `flush_pseudos_of_contents` makes those of
    elements with `display: contents` in time.
  - What is hidden is not laid out, see `dispatch_child_layout` in `src/layout/mod.rs`. The original crashed
    if it had been a part of a line.
- `::before` and `::after` are also shown for elements inside of others in a line, such as an icon in a link.
  `find_inline_layout_embedded_boxes` in `src/layout/construct.rs` left them out.
- A floating box in a word is placed once if the word moves to the next line, and percentages of a height that
  depends on the content count as `auto`. Both are in `src/layout/inline/layout.rs`.
- An `<img>` uses the version of its picture that fits best, out of `srcset`, `sizes` and the `<source>` elements
  of a `<picture>`. `src/source_set.rs` picks it, for as many pixels as `image_density` in `DocumentConfig` asks
  for, and `update_image` in `src/mutator.rs` does so again when something changes. The picture gets the size that
  goes with its version, also from the `<source>` (`offered_size` in `src/node/element.rs`). The original only
  knows `src`. The `Accept` header for pictures in `src/document.rs` names the formats that can be shown.
- An `<img>` knows why its picture is missing (`image_problem` in `src/node/element.rs`). With the attribute
  `ocelot-described`, it is laid out like a `<span>` with the text that is in it, until it has a picture. See
  `is_replaced_element` in `src/layout/replaced.rs`. The original leaves no room for it.
- All text can be shown in one font while styles keep the fonts of the page. In fonts that draw a symbol for its
  name, another text can take the place of the name. `set_up_text` in `src/text/setup.rs` sets both up.
- Then only the fonts are loaded that have icons in them, and not before there is an icon to show. The original loads all
  fonts of a page. `src/text/icons.rs` notes the `@font-face` rules, chooses a font, and gives each icon a character of
  its own in the layout, so that there is room for it. `BaseDocument::icon` has its outline.
- What is in a component appears in the slots of its shadow tree. `set_shadow_trees` in `src/slots.rs` says what
  belongs where, and `fill_slots` and `empty_slots` swap the children only while boxes are made. Selectors and
  scripts see the page as it was written, but what is in a slot inherits from the slot.
- Shadow trees have styles of their own, with `:host`, `::slotted()` and `::part()`. The original has no shadow
  trees at all. Here they are elements called `ocelot-shadow`, one of the children of their component.
  `src/shadow.rs` keeps the stylesheets of each one, and `src/stylo/dom.rs` tells Stylo where they are. Equal
  stylesheets share what is in them, so that hundreds of the same component take little time.
- Custom elements only match `:defined` after `set_defined` in `src/mutator.rs` was called for them. In the
  original, nothing matches it. `set_defined` also notes if an element works as a field of a form, for `is_field` in
  `src/node/node.rs`.
- `get_elements_by_id` in `src/query_selector.rs` gives all elements with an id. The original only gives the first
  one, but every shadow tree can use the same ids.
- A new `order` counts for the box around, also if there are elements with `display: contents` in between. See
  `propagate_damage_flags` in `src/layout/damage.rs`.
- Stylesheets count in the order of the page, wherever scripts add them or move them to. `flush_page_styles` in
  `src/page_styles.rs` tells Stylo about that order right before styles are worked out. The original goes by the
  numbers of the elements instead, which are only in the order of the page until a script changes something.
  `set_adopted_stylesheets` in `src/shadow.rs` adds stylesheets that are not an element. They come after the others.
- A stylesheet has no effect if its `<link>` is gone before it arrives, see `load_resource` in `src/document.rs`.
- Scripts can change single rules in every stylesheet, also in those that they have made. The functions in
  `src/cssom.rs` take the stylesheet, where the original takes the element that it belongs to. New ones replace all
  rules, or the media queries of a stylesheet or a rule, and one gives the text of a rule. `note_sheet_change` in
  `src/shadow.rs` finds out whether the page or a shadow tree uses the stylesheet.
- What a script sets in a `style` also takes the place of something `!important`, see `set_declarations` in
  `src/resolved_style.rs`. In the original, the important value stays.
- Styles can depend on the size of the box that something is in (container queries). `src/containers.rs` keeps the
  sizes, and `query_container_size` in `src/stylo/dom.rs` hands them to Stylo. `resolve_at_frame_time` in
  `src/resolve.rs` works out the styles in a container again when its size turns out to be another one, before
  anyone sees the page. `contain_width` in `src/layout/mod.rs` makes sure that the width of a container does not
  depend on what is in it. `is_asked_for_size` in `src/node/node.rs` saves the work where no style depends on a
  container. The original does not have any of this.
- `:dir()` goes by the attribute `dir` of an element and of those around it, or by its text, see `src/direction.rs`.
  `restyle_for_attribute_change` in `src/mutator.rs` notices when it changes. `:paused` matches every video, as none
  plays within the page, and `:muted` those that say so. The original has none of these.
- `:lang()` goes by `xml:lang` or `lang` of an element and of those around it, see `src/language.rs`. The original
  has `lang_attr` and `match_element_lang` in `src/stylo/dom.rs`, but they do nothing.
- Every state that Stylo knows can match, such as `:placeholder-shown`, `:read-only`, `:invalid`, `:target` and
  `:popover-open`. `match_non_ts_pseudo_class` in `src/stylo/dom.rs` looks at the `element_state` of the element, where
  the original says no to most of them. `set_states` in `src/document.rs` changes it. Ocelot works out the states of
  a page, see its `src/states.rs`.
- Components can have states of their own for `:state()`. `set_custom_state` in `src/document.rs` changes them.
- `src/stylo/prefs.rs` turns on `@scope`, `:nth-child()` with `of`, and some rules that have no effect but that pages
  and scripts expect to be there. `flush_page_styles` in `src/page_styles.rs` tells Stylo which element a stylesheet
  is in, for `@scope`.
- A box in a line whose own text has no size, or that is in an element whose text has none, is level with the middle of
  the text around it. See `vertical_align_of_box` in `src/text/parley/stylo_to_parley.rs` and `middle_of_text_around`
  in `src/layout/inline/build.rs`. In the original, such boxes are too high or too low.
- The pictures that boxes have behind their content can come in several versions, with `image-set()`. `address_of` in
  `src/util.rs` gives the address of the one that Stylo has chosen. The original only loads those that have a single
  version.
- `content: url()` shows pictures, see `src/layout/content.rs`. In `::before` and `::after`, they are boxes between the
  texts, and `clear_damage_and_dirty_flags` in `src/layout/damage.rs` also looks at them there. In other elements, a
  picture replaces everything inside once it has arrived, and `shown_image` gives it. Everything
  inside keeps its damage until it is shown again. The original leaves these pictures out.
- Counters and quotation marks in `content` are shown, and the numbers of lists are one of these counters. `count` in
  `src/layout/counters.rs` works them out for the whole page before boxes are made, and marks every element that shows
  another one than before. `src/layout/numbers.rs` writes the numbers, also for `@counter-style`, and
  `src/layout/quotes.rs` has the marks of each language. `set_marker` in `src/layout/list.rs` gives a list item its
  number, or the `content` of its `::marker`. `start`, `reversed`, `value` and `type` are hints in
  `src/stylo/presentational_hints.rs`. The original leaves counters and marks out, starts each list on its own, and
  only writes decimals and letters.
- `compute_table_layout` in `src/layout/table.rs` rounds the height of the lines between the rows of a table to whole
  rows of a terminal, which means that thin ones take no room.
- The picture of `border-image` is loaded in the same way as those of `background-image` and `mask-image`, see
  `border_images` in `src/node/element.rs`. The original does not load it.
- `src/layout/subgrid.rs` tells the layout which grids use the columns or rows of the grid around them. Taffy works them
  out, also in a way that is new.
- `isolate` in `src/layout/paint_tree.rs` gives some boxes a list of their own for what is painted in them, as if they had
  a layer, but they keep their place among the others. Ocelot draws the areas that scroll by themselves with that.
- With one font for everything, `vertical-align` does not move text, see `style` in
  `src/text/parley/stylo_to_parley.rs`. A raised text would get a row of its own. Boxes in a line
  stay where they are if they are moved by less than half of a row.
- `build_on_threads` in `src/resolve.rs` builds the texts of long pages on several threads with large stacks.

Ocelot uses this copy through `[patch.crates-io]` in its `Cargo.toml`. Another version of Blitz needs a new
copy with the same changes, unless it does this itself. These tests fail without them: `tables_have_captions`,
`captions_leave_the_columns_of_a_table_alone`, `columns_get_the_part_of_a_table_that_they_ask_for`, `everything_in_a_table_is_shown`,
`pictures_in_frames_are_shown`, `boxes_that_float_can_have_labels`, `scripts_can_change_tables`,
`photos_are_shown_upright`, `what_boxes_cut_off_does_not_make_pages_longer`,
`the_height_of_a_page_follows_what_boxes_cut_off`, `boxes_that_wait_below_the_window_are_not_there`,
`boxes_outside_of_the_window_do_not_make_the_page_larger`, `rows_do_not_need_a_table`,
`scripts_can_change_rows_without_a_table`, `wide_tables_are_split_like_on_paper`,
`split_tables_keep_cells_that_span_others`, `scripts_can_change_tables_that_are_too_wide`,
`areas_stay_open_while_scripts_add_styles`, `pages_can_say_what_their_links_are_relative_to`,
`pages_load_their_files_from_where_they_say`, `forms_go_where_the_page_says`,
`scripts_follow_the_base_of_the_page`, `the_styles_of_a_page_change_its_pictures`,
`texts_are_as_large_as_pictures_say`, `changes_of_styles_show_in_pictures`, `html_in_pictures_can_be_read`,
`pictures_fit_the_place_that_they_have`, `badges_can_be_read`, `shapes_have_sizes`,
`texts_in_pictures_have_sizes`, `scripts_find_their_way_in_pictures`, `videos_show_their_preview_pictures`,
`scripts_can_change_the_preview_picture`, `formulas_are_readable_until_scripts_draw_them`,
`styles_only_count_as_part_of_the_page`, `pictures_are_only_as_detailed_as_cells_need`,
`pictures_come_in_a_kind_and_shape_that_suits`, `versions_of_pictures_have_their_own_size`,
`scripts_know_which_version_of_a_picture_is_shown`, `icon_fonts_do_not_show_the_names_of_icons`,
those in `src/tests/icon_fonts.rs`,
`missing_pictures_have_their_description`, `descriptions_come_and_go_in_every_kind_of_box`,
`content_appears_where_its_slot_is`, `content_moves_between_slots`, `articles_can_be_made_of_components`,
`boxes_with_a_layer_are_above_others`, `boxes_are_in_front_of_what_they_are_in`,
`placed_boxes_are_in_the_order_of_the_page`,
`texts_of_styles_can_be_anywhere_in_a_line`, `texts_can_stand_for_a_picture`,
`boxes_without_a_text_are_level_with_the_text_beside_them`, `pictures_are_level_with_other_boxes`,
`pictures_are_level_with_the_text_around_those_without_a_size`,
`tables_have_lines`, `pictures_are_cut_into_borders`, `scripts_can_change_the_picture_of_a_border`,
`pages_can_offer_several_versions_of_a_picture`, `scripts_can_insert_pictures_with_styles`, most of those in
`src/tests/inserted.rs` and `src/tests/counters.rs`,
`rows_of_tables_have_places`, `areas_look_the_same_however_they_are_drawn`, `updated_layouts_look_like_new_ones`, `changed_components_have_the_styles_of_new_ones`,
`changed_containers_have_the_styles_of_new_ones`, the tests in `src/tests/containers.rs` and
`src/script/tests/containers.rs`, those in `src/script/tests/order.rs`, `src/script/tests/rules.rs`,
`src/script/tests/selectors.rs` and `src/tests/selectors.rs`, and
most of the other tests in `src/tests/components.rs`, `src/script/tests/components.rs`, `src/tests/states.rs` and
`src/script/tests/states.rs`, and those in `src/script/tests/fields.rs` and
`src/script/tests/pointing.rs`.
`updated_layouts_look_like_new_ones` has a page for each of the changes that it is about, and also makes
random ones. Without `build_on_threads` and `is_asked_for_size`, everything works, but some pages take longer.
