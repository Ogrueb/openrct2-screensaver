#!/usr/bin/env bash
# Every call suite against the ported crates, then every command-line case through the joined program.
# Run from the repository root after cargo build --release in rewrite/.
set -u
export RCT_SCREENSAVER_ROOT="$PWD"
T=rewrite/target/release
run() { python3 rewrite/check/calls.py "$@" 2>&1 | tail -1; }
python3 rewrite/check/run.py --suite zstd --driver $T/parkread-driver 2>&1 | tail -1
python3 rewrite/check/run.py --suite park --driver $T/parkread-driver 2>&1 | tail -1
python3 rewrite/check/run.py --suite spots --driver $T/spots-driver 2>&1 | tail -1
run --suite data --driver $T/textkit-driver --only tomlwrite.,cameralog.
run --suite data --driver $T/parkdata-driver --only userdata.,livefile.,profiles.,companions.,nedesigns.,parkinfo.
run --suite img --driver $T/icons-driver --only mkicons.,mkmenuicon.
run --suite img --driver $T/frames-driver --only mkframe.
run --suite gen --driver $T/viewgen-driver --only mksequence.spot_views,mksequence.spot_holds,mksequence.tower_views,mksequence.district_views,mksequence.grid_views,mksequence.screen_extent,mksequence.fit_zoom,mksequence.overview_zoom,districts.
run --suite gen --driver $T/routes-driver --only mksequence.ride_pans,mksequence.track_parts,mksequence.convex_hull,mksequence.box_hull,mksequence.outside_share,mksequence.circuit_order,mksequence.route_cost,mksequence.route_legs,mksequence.in_route,mksequence.route_stops,mksequence.nudge_pans,mksequence.bead_views,mksequence.path_fill,mksequence.pan_length,mksequence.pan_timing,mksequence.park_duration,mksequence.plan_pan,mksequence.pan_pairs,mksequence.stretch_pans,mksequence.pan_speeds,mksequence.pan_tolerance,mksequence.route_metrics,mksequence.screen_point,mksequence.companion_views,mksequence.spot_zoom,mksequence.is_cut,mksequence.place_cuts,mksequence.place_shows
run --suite pipe --driver $T/pipeline-driver --only mksequence.trimmed_range,mksequence.content_bounds,mksequence.slug,mksequence.park_key,mksequence.edits_path,mksequence.load_edits,mksequence.pinned,mksequence.save_edits,mksequence.map_size,mksequence.angle_weight,mksequence.resolve_park,mksequence.write_script,mksequence.zoom_offset,mksequence.scale_views,mksequence.event_facts,mksequence.park_settings,mksequence.settings_changes,mksequence.event_change,mksequence.park_settings_profiles,mksequence.write_park_settings,mksequence.playlist_data,mksequence.prepare,mksequence.companion_context,mksequence.changed_parks,mksequence.gallery_folders,mksequence.gallery_copy,mksequence.build,mksequence.load_built,mksequence.apply_live_edits,mksequence.playlist_name,mksequence.generation_values,mksequence.apply_generation,mksequence.apply_props,mksequence.reorder_parks,ridesurvey.,viewstability.,cli/build-,cli/ridesurvey,cli/viewstability
run --suite pipe --driver $T/imports-driver --only importparks.,bundle.
run --suite pipe --driver $T/livetasks-driver --only mksequence.read_store,mksequence.pull_edits,mksequence.merge_edits,mksequence.pull_props,mksequence.write_props,mksequence.update_plugin_store,mksequence.check_installable,mksequence.register_generator,mksequence.write_playlists_list,mksequence.write_json_atomic,mksequence.live_build_paths,mksequence.live_build,mksequence.task_result_path,mksequence.registered_playlist,mksequence.bake_live,mksequence.user_profile_files,mksequence.live_export,mksequence.live_import,mksequence.toml_string,mksequence.entry_file,mksequence.write_playlist_text,mksequence.add_park_entry,mksequence.new_playlist_target,mksequence.registered_playlists,mksequence.forget_old_live,mksequence.task_failed,mksequence.import_downloads,mksequence.objects_notes,mksequence.needs_import,mksequence.read_park_list,mksequence.add_one_park,mksequence.live_add,mksequence.draft_name,mksequence.live_new,mksequence.live_new_parks,mksequence.gallery_park_details,mksequence.gallery_details,mksequence.live_copy,mksequence.install_companions,mksequence.install,bakelive.,cli/install,cli/live-,cli/gallery-,cli/bakelive
run --suite game --driver $T/renders-driver --only renderviews.,drawviews.
run --suite game --driver $T/perftools-driver --only perfreport.,perfrun.
for s in data img pipe game; do run --suite $s --cli $T/rct --only cli; done
run --suite e2e --cli $T/rct
rm -rf perf/baselines
