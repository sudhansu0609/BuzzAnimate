//! The primitives the JavaScript prelude is built on.
//!
//! Everything here is a plain function on a hidden `__host` object. The shape
//! of the API a user sees — `document.width`, `timeline.layers[0].name` — is
//! assembled from these by `prelude.js`.
//!
//! Keeping the split means the Rust side never deals with property accessors,
//! prototypes or `this`, and the part that has to match Animate is written in
//! JavaScript where it can be read against Animate's own documentation.
//!
//! # Indices
//!
//! Layers are addressed by index from the front of the stack, as Animate's
//! `timeline.layers` array is. Every function that takes one range-checks it
//! and throws, because a script that quietly does nothing is far harder to
//! debug than one that stops and says which index was wrong.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use buzz_geom::{Affine, Rect, Shape as _};
use buzz_scene::{LayerId, LayerKind, ObjectId, ShapeData, SymbolKind};
// Aliased: `buzz_scene::Object` is the document's object; `rquickjs::Object`
// (imported below, unaliased) is a JS object. The JSFL command-shelf section
// near the bottom of this file is the one place both are needed together.
use buzz_scene::Object as SceneObject;
use peniko::Color;
use rquickjs::{Ctx, Function, Object, Result as JsResult};

use crate::State;

/// Attach one host function, giving it a clone of the shared state.
///
/// A macro rather than a generic helper because rquickjs derives a function's
/// arity from the closure's *parameter list*: a helper taking a tuple compiles
/// to a one-argument JavaScript function, and there is no bound that says
/// otherwise. Expanding to a closure with the real parameters is what makes a
/// two-argument host function actually take two arguments.
macro_rules! host_fn {
    ($ctx:expr, $host:expr, $state:expr, $name:literal, |$s:ident $(, $arg:ident : $ty:ty)*| $body:block) => {{
        let shared = Rc::clone($state);
        let function = Function::new($ctx.clone(), move |$($arg: $ty),*| {
            let $s = &shared;
            // The annotation pins the error type. Without it a body whose only
            // statement is `Ok(...)` leaves the error generic, and rquickjs
            // cannot work out what kind of function it is being handed.
            //
            // The closure is load-bearing rather than redundant: it is what
            // gives each body its own `return`, so `return Err(throw(...))`
            // inside a host function fails that call rather than abandoning
            // the installation of every function after it.
            #[allow(
                clippy::redundant_closure_call,
                reason = "the closure scopes `return` to one host function"
            )]
            let result: JsResult<_> = (|| $body)();
            result
        })?;
        $host.set($name, function)?;
    }};
}

// Shared with `film`, which installs the calls that build a whole film onto the
// same `__host` object. Split by subject rather than by mechanism: the two use
// the same macro, the same state and the same error helper, and what separates
// them is that one automates a *document* and the other automates a *shot*.
pub(crate) use host_fn;

/// Bind every primitive onto a `__host` global.
pub(crate) fn install(ctx: &Ctx<'_>, state: &Rc<RefCell<State>>) -> JsResult<()> {
    let host = Object::new(ctx.clone())?;

    // -- output -------------------------------------------------------------
    host_fn!(ctx, host, state, "trace", |state, text: String| {
        state.borrow_mut().trace.push(text);
        Ok(())
    });

    // -- the questions a script asks of a person -----------------------------
    //
    // Nobody is watching a script run, so a modal question has nobody to
    // answer it. Recording it and answering with the default is what lets the
    // rest of the script run; the host shows the list when it is over.
    host_fn!(ctx, host, state, "alert", |state, text: String| {
        state.borrow_mut().alerts.push(text);
        Ok(())
    });
    host_fn!(
        ctx,
        host,
        state,
        "askedWith",
        |state, question: String, answer: String| {
            state
                .borrow_mut()
                .alerts
                .push(format!("{question} - answered {answer:?}"));
            Ok(())
        }
    );
    // `prompt`, kept apart from `askedWith` above so a caller can tell a real
    // question from an alert or a confirm. Unattended — `context.prompt_answers`
    // empty — this answers with `default`, exactly what `askedWith` already
    // did; a caller that collected the questions from a first, discarded run
    // and is now running for real passes the answers back here, indexed by
    // the order the script asks them in.
    host_fn!(
        ctx,
        host,
        state,
        "prompt",
        |state, question: String, default: String| {
            // A host that can ask a person does (J6): the answer is theirs, and
            // closing the dialog is a cancel, which a script sees as `null`.
            if let Some(answer) = crate::symtl::ask(
                state,
                crate::Question::Prompt { message: question.clone(), default: default.clone() },
            ) {
                let reply = match answer {
                    crate::Answer::Text(t) => Some(t),
                    _ => None,
                };
                let mut s = state.borrow_mut();
                s.prompts.push((question.clone(), default));
                s.alerts.push(format!("{question} - answered {reply:?}"));
                return Ok(reply);
            }
            let mut s = state.borrow_mut();
            let index = s.prompt_index;
            s.prompt_index += 1;
            let answer = s
                .context
                .prompt_answers
                .get(index)
                .cloned()
                .unwrap_or_else(|| default.clone());
            s.prompts.push((question.clone(), default));
            s.alerts.push(format!("{question} - answered {answer:?}"));
            Ok(Some(answer))
        }
    );

    // -- the script shelf ---------------------------------------------------
    //
    // Animate hands scripts the Configuration folder as a `file:///` URI and
    // lets them pull each other in from it. A shelf of commands is written
    // against that: a shared settings file first, then the command itself.
    host_fn!(ctx, host, state, "configUri", |state| {
        Ok(state
            .borrow()
            .context
            .config_dir
            .as_deref()
            .map(path_to_uri)
            .unwrap_or_default())
    });
    host_fn!(ctx, host, state, "readScript", |state, uri: String| {
        let borrowed = state.borrow();
        let Some(root) = borrowed.context.config_dir.clone() else {
            return Err(throw(
                "this script asked to read another script, and no script folder is configured",
            ));
        };
        drop(borrowed);
        let path = uri_to_path(&uri)?;
        // **Confined to the folder.** A `..` in the URI, or an absolute path
        // somewhere else entirely, must not turn scripting into a way to read
        // the disk. Canonicalised first so the check cannot be walked around.
        let (real, root) = match (path.canonicalize(), root.canonicalize()) {
            (Ok(a), Ok(b)) => (a, b),
            _ => return Err(throw(&format!("no script at {uri}"))),
        };
        if !real.starts_with(&root) {
            return Err(throw(&format!(
                "{uri} is outside the script folder, which scripts may not read past"
            )));
        }
        let text = std::fs::read_to_string(&real)
            .map_err(|e| throw(&format!("could not read {uri}: {e}")))?;
        // The user's changed settings for an included file (J5).
        let stem = real
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let mine: Vec<(String, String)> = state
            .borrow()
            .context
            .overrides
            .iter()
            .filter(|(s, _, _)| s.eq_ignore_ascii_case(&stem))
            .map(|(_, n, l)| (n.clone(), l.clone()))
            .collect();
        Ok(crate::tunables::apply(&text, &mine))
    });

    // -- document properties ------------------------------------------------
    host_fn!(ctx, host, state, "docWidth", |state| {
        Ok(state.borrow().scene().stage().size.width)
    });
    host_fn!(ctx, host, state, "docHeight", |state| {
        Ok(state.borrow().scene().stage().size.height)
    });
    host_fn!(ctx, host, state, "setDocSize", |state, w: f64, h: f64| {
        let mut s = state.borrow_mut();
        let size = &mut s.scene_mut().stage_mut().size;
        if w > 0.0 {
            size.width = w;
        }
        if h > 0.0 {
            size.height = h;
        }
        Ok(())
    });
    host_fn!(ctx, host, state, "frameRate", |state| {
        Ok(state.borrow().scene().stage().frame_rate)
    });
    host_fn!(ctx, host, state, "setFrameRate", |state, rate: f64| {
        if rate > 0.0 {
            state.borrow_mut().scene_mut().stage_mut().frame_rate = rate;
        }
        Ok(())
    });
    host_fn!(ctx, host, state, "backgroundColor", |state| {
        Ok(to_hex(state.borrow().scene().stage().background))
    });
    host_fn!(
        ctx,
        host,
        state,
        "setBackgroundColor",
        |state, hex: String| {
            let color = parse_color(&hex)?;
            state.borrow_mut().scene_mut().stage_mut().background = color;
            Ok(())
        }
    );

    // -- layers -------------------------------------------------------------
    host_fn!(ctx, host, state, "layerCount", |state| {
        Ok(state.borrow().scene().layers().len() as i32)
    });
    host_fn!(ctx, host, state, "layerName", |state, index: i32| {
        let s = state.borrow();
        Ok(layer_at(&s, index)?.name.clone())
    });
    host_fn!(
        ctx,
        host,
        state,
        "setLayerName",
        |state, index: i32, name: String| {
            let id = layer_id(&state.borrow(), index)?;
            if hands_off(state, id, "renamed") {
                return Ok(());
            }
            state
                .borrow_mut()
                .scene_mut()
                .update_layer(id, |l| l.name = name);
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "layerVisible", |state, index: i32| {
        let s = state.borrow();
        Ok(layer_at(&s, index)?.visible)
    });
    host_fn!(
        ctx,
        host,
        state,
        "setLayerVisible",
        |state, index: i32, on: bool| {
            let id = layer_id(&state.borrow(), index)?;
            state
                .borrow_mut()
                .scene_mut()
                .update_layer(id, |l| l.visible = on);
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "layerLocked", |state, index: i32| {
        let s = state.borrow();
        Ok(layer_at(&s, index)?.locked)
    });
    host_fn!(
        ctx,
        host,
        state,
        "setLayerLocked",
        |state, index: i32, on: bool| {
            let id = layer_id(&state.borrow(), index)?;
            state
                .borrow_mut()
                .scene_mut()
                .update_layer(id, |l| l.locked = on);
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "layerDepth", |state, index: i32| {
        let s = state.borrow();
        Ok(layer_at(&s, index)?.depth)
    });
    host_fn!(
        ctx,
        host,
        state,
        "setLayerDepth",
        |state, index: i32, depth: f64| {
            if !depth.is_finite() {
                return Err(throw("layer depth must be a finite number"));
            }
            let id = layer_id(&state.borrow(), index)?;
            state
                .borrow_mut()
                .scene_mut()
                .update_layer(id, |l| l.depth = depth);
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "addNewLayer", |state, name: String| {
        let mut s = state.borrow_mut();
        let name = if name.is_empty() {
            format!("Layer_{}", s.scene().layers().len() + 1)
        } else {
            name
        };
        s.scene_mut().add_layer(name, LayerKind::Normal);
        Ok(())
    });
    host_fn!(ctx, host, state, "deleteLayer", |state, index: i32| {
        let id = layer_id(&state.borrow(), index)?;
        let mut s = state.borrow_mut();
        // Animate refuses to remove the last layer: a document with none has
        // nowhere to draw.
        if s.scene().layers().len() <= 1 {
            return Err(throw("a document must keep at least one layer"));
        }
        s.scene_mut().remove_layer(id);
        // The layer the script was on is still the one it is on: the rows
        // below the deleted one moved up. Deleted itself, the next row is.
        let last = s.scene().layers().len() as i32 - 1;
        if let Some(current) = s.selected_layer {
            s.selected_layer = Some(if current > index { current - 1 } else { current.min(last) });
        }
        s.selected_ranges.retain(|r| r.0 != index);
        for r in &mut s.selected_ranges {
            if r.0 > index {
                r.0 -= 1;
            }
        }
        Ok(())
    });

    // -- frames -------------------------------------------------------------
    host_fn!(ctx, host, state, "frameCount", |state| {
        Ok(state.borrow().scene().frame_count() as i32)
    });
    host_fn!(ctx, host, state, "currentFrame", |state| {
        Ok(state.borrow().context.current_frame as i32)
    });
    // -- `fl.buzzAnimate`: what only BuzzAnimate does ---------------------------
    host_fn!(ctx, host, state, "dialogueLineEnd", |state, frame: i32| {
        let s = state.borrow();
        // Half a second of quiet ends a line; a breath inside one is shorter.
        let pause = (s.scene().stage().frame_rate * 0.5).round().max(1.0) as usize;
        Ok(s.context
            .dialogue
            .as_ref()
            .and_then(|d| crate::line_end(d, frame.max(0) as u32, pause))
            .map_or(-1, |f| f as i32))
    });
    host_fn!(ctx, host, state, "listenerDirection", |state| {
        Ok(state.borrow().context.listener.map_or_else(Vec::new, |(x, y)| vec![x, y]))
    });
    host_fn!(ctx, host, state, "requestLipSync", |state, start: i32, end: i32| {
        if start < 0 || end <= start {
            return Err(throw("lipSync needs a start frame and a later end frame"));
        }
        state.borrow_mut().context.lip_sync = Some((start as u32, end as u32));
        Ok(())
    });
    host_fn!(ctx, host, state, "setCurrentFrame", |state, frame: i32| {
        if frame < 0 {
            return Err(throw("a frame number cannot be negative"));
        }
        state.borrow_mut().context.current_frame = frame as u32;
        Ok(())
    });
    host_fn!(ctx, host, state, "insertFrames", |state, count: i32| {
        let (id, frame) = target(&state.borrow())?;
        let mut s = state.borrow_mut();
        for _ in 0..count.max(0) {
            s.scene_mut().update_layer(id, |l| {
                l.frames.insert_frame(frame);
            });
        }
        Ok(())
    });
    host_fn!(ctx, host, state, "insertKeyframe", |state| {
        let (id, frame) = target(&state.borrow())?;
        if hands_off(state, id, "keyed") {
            return Ok(());
        }
        let mut s = state.borrow_mut();
        let graphics = s.scene().graphic_lengths();
        s.scene_mut().insert_keyframe_as_shown(id, frame, &graphics);
        Ok(())
    });
    host_fn!(ctx, host, state, "insertBlankKeyframe", |state| {
        let (id, frame) = target(&state.borrow())?;
        if hands_off(state, id, "keyed") {
            return Ok(());
        }
        state.borrow_mut().scene_mut().update_layer(id, |l| {
            l.frames.insert_blank_keyframe(frame);
        });
        Ok(())
    });

    // -- drawing ------------------------------------------------------------
    // Two functions rather than one with a `kind` argument: rquickjs binds
    // native functions up to seven parameters, and a shape needs four for its
    // rectangle plus three for its paint. That is exactly seven.
    host_fn!(
        ctx,
        host,
        state,
        "addRectangle",
        |state, l: f64, t: f64, r: f64, b: f64, fill: String, stroke: String, width: f64| {
            add_shape(state, false, l, t, r, b, &fill, &stroke, width)
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "addOval",
        |state, l: f64, t: f64, r: f64, b: f64, fill: String, stroke: String, width: f64| {
            add_shape(state, true, l, t, r, b, &fill, &stroke, width)
        }
    );

    // -- animation ----------------------------------------------------------
    //
    // Everything below drives the *document model*, not the editor's commands.
    //
    // A script holds a working copy of the scene and reads back what it wrote;
    // a command needs the editor's selection, style and undo stack, and running
    // one in the middle of a script would be writing to a different document
    // from the one the next line reads. So the automation a script gets is the
    // model's own vocabulary — tweens, camera keys, modifiers, performances —
    // rather than a way to press the menu items.

    host_fn!(
        ctx,
        host,
        state,
        "setTween",
        |state, layer: i32, frame: u32, kind: String| {
            let mut s = state.borrow_mut();
            let id = layer_id(&s, layer)?;
            let tween = match kind.as_str() {
                "motion" => buzz_scene::Tween::motion(),
                "classic" => buzz_scene::Tween::classic(),
                "shape" => buzz_scene::Tween::shape(),
                "none" => buzz_scene::Tween::default(),
                other => {
                    return Err(throw(&format!(
                        "unknown tween {other:?}; expected motion, classic, shape or none"
                    )));
                }
            };
            let mut set = false;
            s.scene_mut().update_layer(id, |l| {
                set = l.frames.set_tween(frame, tween);
            });
            if !set {
                return Err(throw(&format!(
                    "frame {frame} of layer {layer} has no keyframe to tween from"
                )));
            }
            Ok(())
        }
    );

    host_fn!(
        ctx,
        host,
        state,
        "setEase",
        |state, layer: i32, frame: u32, strength: f64| {
            let mut s = state.borrow_mut();
            let id = layer_id(&s, layer)?;
            let mut set = false;
            s.scene_mut().update_layer(id, |l| {
                let mut tween = l.frames.tween_at(frame);
                if !tween.is_active() {
                    return;
                }
                // Animate's own number: -100 slows in, +100 slows out.
                tween.easing = buzz_scene::Easing::Strength(strength.clamp(-100.0, 100.0));
                set = l.frames.set_tween(frame, tween);
            });
            if !set {
                return Err(throw(&format!(
                    "frame {frame} of layer {layer} has no tween to ease"
                )));
            }
            Ok(())
        }
    );

    // -- the camera ---------------------------------------------------------
    host_fn!(ctx, host, state, "setCameraEnabled", |state, on: bool| {
        state.borrow_mut().scene_mut().camera_mut().enabled = on;
        Ok(())
    });

    host_fn!(
        ctx,
        host,
        state,
        "setCameraKey",
        |state, frame: u32, x: f64, y: f64, zoom: f64, rotation: f64| {
            let mut s = state.borrow_mut();
            let camera = s.scene_mut().camera_mut();
            camera.enabled = true;
            let mut key = buzz_scene::CameraKey::new(frame, buzz_geom::Point::new(x, y));
            key.zoom = if zoom > 0.0 { zoom } else { 1.0 };
            key.rotation = rotation.to_radians();
            // A scripted camera moves between its keys, as it always did.
            key.tween = true;
            camera.set_key(key.clamped());
            Ok(())
        }
    );

    host_fn!(ctx, host, state, "removeCameraKey", |state, frame: u32| {
        Ok(state
            .borrow_mut()
            .scene_mut()
            .camera_mut()
            .remove_key(frame))
    });

    host_fn!(
        ctx,
        host,
        state,
        "setFocusKey",
        |state, frame: u32, depth: f64, aperture: f64| {
            let mut s = state.borrow_mut();
            s.scene_mut()
                .camera_mut()
                .set_focus_key(buzz_scene::FocusKey {
                    frame,
                    focus_depth: depth,
                    aperture: aperture.max(0.0),
                });
            Ok(())
        }
    );

    host_fn!(
        ctx,
        host,
        state,
        "setShutter",
        |state, shutter: f64, samples: i32| {
            let mut s = state.borrow_mut();
            let camera = s.scene_mut().camera_mut();
            camera.shutter = shutter.max(0.0);
            if samples > 0 {
                camera.blur_samples = samples as u32;
            }
            Ok(())
        }
    );

    // -- live modifiers -----------------------------------------------------
    host_fn!(
        ctx,
        host,
        state,
        "addWiggle",
        |state, amplitude: f64, frequency: f64| {
            let modifier = buzz_scene::Modifier::Wiggle {
                amplitude,
                frequency,
            };
            add_modifier(state, modifier)
        }
    );

    host_fn!(
        ctx,
        host,
        state,
        "addSpring",
        |state, stiffness: f64, damping: f64, coupling: f64| {
            let modifier = buzz_scene::Modifier::Spring {
                root: 0,
                stiffness,
                damping,
                coupling,
            };
            add_modifier(state, modifier)
        }
    );

    host_fn!(ctx, host, state, "clearModifiers", |state| {
        let mut s = state.borrow_mut();
        let ids = s.context.selection.clone();
        if ids.is_empty() {
            return Err(throw("nothing is selected to clear modifiers from"));
        }
        for id in ids {
            s.scene_mut().update_object_across(0, u32::MAX, id, |o| {
                o.modifiers.clear();
            });
        }
        Ok(())
    });

    // -- text ---------------------------------------------------------------
    host_fn!(
        ctx,
        host,
        state,
        "addText",
        |state, x: f64, y: f64, content: String, size: f64, font: String| {
            let mut s = state.borrow_mut();
            let layer = s
                .context
                .active_layer
                .or_else(|| s.scene().layers().iter().next().map(|l| l.id))
                .ok_or_else(|| throw("the document has no layer to put text on"))?;
            let frame = s.context.current_frame;
            let family = (!font.is_empty()).then(|| font.clone());
            let size = if size > 0.0 { size } else { 48.0 };
            let path = buzz_text::outline(&content, size, family.as_deref())
                .ok_or_else(|| throw("there is no font available to draw text with"))?;
            let colour = Color::BLACK;
            let id = s
                .scene_mut()
                .add_shape_at(layer, frame, ShapeData::filled(path, colour))
                .ok_or_else(|| throw("could not put text on that frame"))?;
            s.scene_mut().update_object_at(frame, id, |o| {
                o.transform = Affine::translate((x, y));
                o.text = Some(buzz_scene::TextData::new(&content, size, family.clone()));
            });
            Ok(id.0)
        }
    );

    // -- the performance ----------------------------------------------------
    //
    // The two calls that make a script worth writing: a walk on a character,
    // and a whole staged scene from a line of prose. Both are ordinary layers,
    // shapes and keyframes when they land, so a script can go on to edit what
    // it just produced.

    host_fn!(
        ctx,
        host,
        state,
        "perform",
        |state, object: u64, action: String, from: u32, to: u32| {
            let mut s = state.borrow_mut();
            let action = match action.to_ascii_lowercase().as_str() {
                "walk" => buzz_act::perform::Action::Walk,
                "run" => buzz_act::perform::Action::Run,
                "talk" => buzz_act::perform::Action::Talk,
                "idle" => buzz_act::perform::Action::Idle,
                "sit" => buzz_act::perform::Action::Sit,
                "stand" => buzz_act::perform::Action::Stand,
                "turn" => buzz_act::perform::Action::Turn,
                "point" => buzz_act::perform::Action::Point,
                "reach" => buzz_act::perform::Action::Reach,
                "react" => buzz_act::perform::Action::React,
                other => {
                    return Err(throw(&format!(
                        "unknown action {other:?}; expected walk, run, talk or idle"
                    )));
                }
            };
            if to <= from {
                return Err(throw("a performance needs at least one frame"));
            }
            let performance = buzz_act::perform::Performance::new(action, from..to);
            buzz_act::perform::apply(s.scene_mut(), ObjectId(object), &performance)
                .map(|report| report.keyframes as i32)
                .map_err(|e| throw(&format!("{e}")))
        }
    );

    host_fn!(ctx, host, state, "direct", |state, story: String| {
        let mut s = state.borrow_mut();
        buzz_act::direct(s.scene_mut(), &story)
            .map(|scene| scene.frames as i32)
            .map_err(|e| throw(&format!("{e}")))
    });

    // -- selection ----------------------------------------------------------
    host_fn!(ctx, host, state, "selectionCount", |state| {
        Ok(state.borrow().context.selection.len() as i32)
    });
    host_fn!(ctx, host, state, "selectAll", |state| {
        let mut s = state.borrow_mut();
        let frame = s.context.current_frame;
        let ids: Vec<ObjectId> = s
            .scene()
            .layers()
            .selectable()
            .flat_map(|l| l.objects_at(frame).iter())
            .filter(|o| o.visible && !o.locked)
            .map(|o| o.id)
            .collect();
        s.context.selection = ids;
        Ok(())
    });
    host_fn!(ctx, host, state, "selectNone", |state| {
        state.borrow_mut().context.selection.clear();
        Ok(())
    });
    host_fn!(
        ctx,
        host,
        state,
        "moveSelectionBy",
        |state, dx: f64, dy: f64| {
            if !dx.is_finite() || !dy.is_finite() {
                return Err(throw("a move needs finite distances"));
            }
            let ids = state.borrow().context.selection.clone();
            let mut s = state.borrow_mut();
            for id in ids {
                s.scene_mut().update_object(id, |o| {
                    o.transform = Affine::translate((dx, dy)) * o.transform;
                });
            }
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "deleteSelection", |state| {
        let ids = state.borrow().context.selection.clone();
        let mut s = state.borrow_mut();
        for id in ids {
            s.scene_mut().remove_object(id);
        }
        s.context.selection.clear();
        Ok(())
    });

    // -- library and symbols ------------------------------------------------
    host_fn!(ctx, host, state, "libraryItemCount", |state| {
        Ok(state.borrow().scene().library().len() as i32)
    });
    host_fn!(ctx, host, state, "libraryItemName", |state, index: i32| {
        let s = state.borrow();
        let names: Vec<String> = s.scene().library().iter().map(|x| x.name.clone()).collect();
        names
            .get(index.max(0) as usize)
            .cloned()
            .ok_or_else(|| throw(&format!("there is no library item {index}")))
    });
    host_fn!(
        ctx,
        host,
        state,
        "convertToSymbol",
        |state, kind: String, name: String, registration: String| {
            let kind = match kind.to_ascii_lowercase().as_str() {
                "graphic" => SymbolKind::Graphic,
                "button" => SymbolKind::Button,
                "movie clip" | "movieclip" | "movie" => SymbolKind::MovieClip,
                other => {
                    return Err(throw(&format!(
                        "unknown symbol type {other:?}; expected \"graphic\", \
                         \"movie clip\" or \"button\""
                    )));
                }
            };

            let ids = state.borrow().context.selection.clone();
            if ids.is_empty() {
                return Err(throw("select something before converting it to a symbol"));
            }

            let (target_layer, frame) = target(&state.borrow())?;
            let mut s = state.borrow_mut();
            // The instance goes back where the artwork came from, on that layer.
            let layer = ids
                .iter()
                .find_map(|id| s.scene().find_object(*id).map(|(l, _)| l))
                .unwrap_or(target_layer);
            // **Registration point** (the third argument, "bottom center" and
            // the like): the symbol's own origin sits there on the artwork, and
            // the instance is placed so nothing moves on the stage. Left off,
            // the symbol keeps the stage's own origin.
            let registration_at = (!registration.trim().is_empty())
                .then(|| {
                    ids.iter()
                        .filter_map(|id| s.scene().find_object(*id).map(|(_, o)| s.scene().resolved_bounds(o)))
                        .reduce(|a, b| a.union(b))
                })
                .flatten()
                .and_then(|bounds| crate::symtl::registration_point(&registration, bounds));

            let name = if name.is_empty() {
                "Symbol".to_string()
            } else {
                name
            };
            let symbol = s.scene_mut().add_symbol(name, kind, None);
            let Some(inner) = s
                .scene()
                .library()
                .get(symbol)
                .and_then(|x| x.layers.iter().next())
                .map(|l| l.id)
            else {
                return Err(throw("the new symbol has no layer to fill"));
            };

            let mut lifted = Vec::new();
            for id in &ids {
                if let Some(mut object) = s.scene_mut().remove_object(*id) {
                    if let Some(p) = registration_at {
                        let o = Arc::make_mut(&mut object);
                        o.transform = Affine::translate((-p.x, -p.y)) * o.transform;
                    }
                    lifted.push(object);
                }
            }
            s.scene_mut().library_mut().update(symbol, |sym| {
                sym.layers.update(inner, |l| {
                    l.frames.set_objects(0, lifted);
                });
            });

            let place = registration_at
                .map(|p| Affine::translate((p.x, p.y)))
                .unwrap_or(Affine::IDENTITY);
            let placed = s.scene_mut().add_instance_at(layer, frame, symbol, place);
            s.context.selection = placed.into_iter().collect();
            Ok(())
        }
    );

    // -- the JSFL command-shelf subset (Impl J) ------------------------------
    //
    // The API a shelf of Animate commands actually calls: per-layer frame
    // arrays, elements with a real matrix, the timeline's own selection of
    // layers and frame ranges, and entering a symbol's timeline in place.
    // Grouped here because the six ported commands
    // (`docs/commands/*.js`) are what it exists for, and reading it against
    // any one of them should make sense of the primitive it calls.

    // -- layer metadata not covered by `Layer` above -------------------------
    host_fn!(ctx, host, state, "layerType", |state, index: i32| {
        let s = state.borrow();
        Ok(layer_kind_str(layer_at(&s, index)?.kind).to_string())
    });
    host_fn!(ctx, host, state, "layerParentIndex", |state, index: i32| {
        let s = state.borrow();
        let l = layer_at(&s, index)?;
        let Some(parent) = l.parent else {
            return Ok(-1i32);
        };
        Ok(s.scene()
            .layers()
            .iter()
            .position(|x| x.id == parent)
            .map(|p| p as i32)
            .unwrap_or(-1))
    });
    // Animate's `layer.parentLayer`: the folder holding the layer, or for a
    // masked or guided layer the mask or guide over it. -1 for none.
    host_fn!(ctx, host, state, "layerContainerIndex", |state, index: i32| {
        let s = state.borrow();
        let l = layer_at(&s, index)?;
        let layers = s.scene().layers();
        let container = layers.mask_for(l.id).or_else(|| layers.guide_for(l.id)).or(l.parent);
        Ok(container
            .and_then(|c| layers.iter().position(|x| x.id == c))
            .map(|p| p as i32)
            .unwrap_or(-1))
    });
    // Setting `parentLayer`: into that folder (a folder only), or out of any
    // with -1 — Animate's way of filing a layer from a script.
    host_fn!(ctx, host, state, "setLayerParentFolder", |state, index: i32, folder: i32| {
        let id = layer_id(&state.borrow(), index)?;
        let folder = if folder < 0 {
            None
        } else {
            let s = state.borrow();
            let f = layer_at(&s, folder)?;
            (f.kind == buzz_scene::LayerKind::Folder).then_some(f.id)
        };
        state.borrow_mut().scene_mut().update_layer(id, |l| l.parent = folder);
        Ok(())
    });
    host_fn!(ctx, host, state, "layerFrameCount", |state, index: i32| {
        let s = state.borrow();
        Ok(layer_at(&s, index)?.frames.length() as i32)
    });

    // -- one frame on one layer: `timeline.layers[i].frames[f]` --------------
    host_fn!(
        ctx,
        host,
        state,
        "frameIsKeyframe",
        |state, layer: i32, frame: u32| {
            let s = state.borrow();
            Ok(layer_at(&s, layer)?.frames.is_keyframe(frame))
        }
    );
    host_fn!(ctx, host, state, "frameStart", |state, layer: i32, frame: u32| {
        let s = state.borrow();
        let l = layer_at(&s, layer)?;
        Ok(l.frames.keyframe_start(frame).unwrap_or(frame) as i32)
    });
    host_fn!(
        ctx,
        host,
        state,
        "frameDuration",
        |state, layer: i32, frame: u32| {
            let s = state.borrow();
            let l = layer_at(&s, layer)?;
            let start = l.frames.keyframe_start(frame).unwrap_or(frame);
            let next = l
                .frames
                .keyframes()
                .iter()
                .map(|k| k.start)
                .find(|s2| *s2 > start)
                .unwrap_or(l.frames.length());
            Ok(next.saturating_sub(start) as i32)
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "frameTweenKind",
        |state, layer: i32, frame: u32| {
            let s = state.borrow();
            let l = layer_at(&s, layer)?;
            Ok(tween_kind_str(l.frames.tween_at(frame).kind).to_string())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "setFrameTweenKind",
        |state, layer: i32, frame: u32, kind: String| {
            let mut s = state.borrow_mut();
            let id = layer_id(&s, layer)?;
            let tween = match kind.as_str() {
                "motion" | "classic" => buzz_scene::Tween::classic(),
                "motion object" => buzz_scene::Tween::motion(),
                "shape" => buzz_scene::Tween::shape(),
                _ => buzz_scene::Tween::default(),
            };
            // Lenient rather than erroring on a frame with no keyframe to
            // carry a tween: several of the ported commands assign
            // `frame.tweenType` outside a `try`/`catch`, on frames their own
            // arithmetic has not always made a keyframe yet, exactly as they
            // do against real Animate.
            s.scene_mut().update_layer(id, |l| {
                l.frames.set_tween(frame, tween);
            });
            Ok(())
        }
    );
    // `frame.name`: the frame label, on the keyframe governing `frame`.
    host_fn!(ctx, host, state, "frameLabel", |state, layer: i32, frame: u32| {
        let s = state.borrow();
        Ok(layer_at(&s, layer)?.frames.keyframe_at(frame).and_then(|k| k.label.clone()).unwrap_or_default())
    });
    host_fn!(ctx, host, state, "setFrameLabel", |state, layer: i32, frame: u32, label: String| {
        let mut s = state.borrow_mut();
        let id = layer_id(&s, layer)?;
        s.scene_mut().update_layer(id, |l| {
            if let Some(start) = l.frames.keyframe_start(frame) {
                l.frames.set_label(start, (!label.is_empty()).then_some(label));
            }
        });
        Ok(())
    });
    // `frame.tweenEasing`: Animate's ease slider on the keyframe governing
    // `frame`, -100 (ease in) ..= 100 (ease out), 0 for none.
    host_fn!(ctx, host, state, "frameTweenEasing", |state, layer: i32, frame: u32| {
        let s = state.borrow();
        let l = layer_at(&s, layer)?;
        let ease = l.frames.keyframe_start(frame).and_then(|start| l.frames.keyframe_at(start)).map(|k| match k.tween.easing {
            buzz_scene::Easing::Strength(v) => v,
            _ => 0.0,
        });
        Ok(ease.unwrap_or(0.0))
    });
    host_fn!(
        ctx,
        host,
        state,
        "setFrameTweenEasing",
        |state, layer: i32, frame: u32, value: f64| {
            let mut s = state.borrow_mut();
            let id = layer_id(&s, layer)?;
            let v = if value.is_finite() { value.clamp(-100.0, 100.0) } else { 0.0 };
            s.scene_mut().update_layer(id, |l| {
                if let Some(start) = l.frames.keyframe_start(frame)
                    && let Some(k) = l.frames.keyframe_at_mut(start)
                {
                    k.tween.easing = if v == 0.0 { buzz_scene::Easing::Linear } else { buzz_scene::Easing::Strength(v) };
                }
            });
            Ok(())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "frameSoundInfo",
        |state, layer: i32, frame: u32| {
            let s = state.borrow();
            let l = layer_at(&s, layer)?;
            let Some(kf) = l.frames.keyframe_at(frame) else {
                return Ok("null".to_string());
            };
            let Some(sound_ref) = &kf.sound else {
                return Ok("null".to_string());
            };
            // The library stores decoded audio, not a path on disk, so there
            // is no real file to hand back. A `file:///`-prefixed name is
            // enough for the one thing the ported script does with it — pull
            // a base name out of the last path segment — and is recorded as
            // a deviation in the port's notes.
            let name = s
                .scene()
                .sounds()
                .get(sound_ref.sound)
                .map(|a| a.file_name())
                .unwrap_or_default();
            let json =
                serde_json::json!({ "name": name, "sourceFilePath": format!("file:///{name}") });
            Ok(json.to_string())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "frameElementIds",
        |state, layer: i32, frame: u32| {
            let s = state.borrow();
            let id = layer_id(&s, layer)?;
            let l = s
                .scene()
                .layers()
                .get(id)
                .ok_or_else(|| throw("that layer is gone"))?;
            let ids: Vec<u64> = l.frames.objects_at(frame).iter().map(|o| o.id.0).collect();
            let mut hint = s.layer_hint.borrow_mut();
            for i in &ids {
                hint.insert(*i, id);
            }
            Ok(serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_string()))
        }
    );

    // -- one element: `frame.elements[i]`, or `document.selection[i]` --------
    host_fn!(
        ctx,
        host,
        state,
        "elementDescribe",
        |state, id: u64, frame: u32| {
            let s = state.borrow();
            let obj = locate_element(&s, id, frame)?;
            let coeffs = obj.transform.as_coeffs();
            let (element_type, symbol_type, lib_name, lib_type, lib_frames, first_frame) =
                match &obj.kind {
                    buzz_scene::ObjectKind::Instance(inst) => {
                        let symbol = s.scene().library().get(inst.symbol);
                        let kind_str = symbol.map(|sy| symbol_kind_str(inst.kind_in(sy))).unwrap_or("");
                        let lib_kind = symbol.map(|sy| symbol_kind_str(sy.kind)).unwrap_or("");
                        let name = symbol.map(|sy| sy.name.clone()).unwrap_or_default();
                        let frames = symbol.map(|sy| sy.layers.frame_count()).unwrap_or(0);
                        (
                            "instance",
                            kind_str,
                            name,
                            lib_kind.to_string(),
                            frames,
                            Some(inst.first_frame),
                        )
                    }
                    buzz_scene::ObjectKind::Group(_) => {
                        ("group", "", String::new(), String::new(), 0, None)
                    }
                    _ => ("shape", "", String::new(), String::new(), 0, None),
                };
            let json = serde_json::json!({
                "elementType": element_type,
                "symbolType": symbol_type,
                "libraryItemName": lib_name,
                "libraryItemType": lib_type,
                "libraryFrameCount": lib_frames,
                "x": coeffs[4],
                "y": coeffs[5],
                "a": coeffs[0], "b": coeffs[1], "c": coeffs[2], "d": coeffs[3],
                "tx": coeffs[4], "ty": coeffs[5],
                "firstFrame": first_frame,
                "lastFrame": obj.instance().map(|i| i.last_frame.map_or(-1, i64::from)),
            });
            Ok(json.to_string())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "elementTransformationPoint",
        |state, id: u64, frame: u32| {
            let s = state.borrow();
            let obj = locate_element(&s, id, frame)?;
            let p = obj.pivot_local();
            Ok(serde_json::json!({"x": p.x, "y": p.y}).to_string())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "setElementXY",
        |state, id: u64, frame: u32, x: f64, y: f64| {
            let mut s = state.borrow_mut();
            let ok = s.scene_mut().update_object_at(frame, ObjectId(id), |o| {
                let c = o.transform.as_coeffs();
                let tx = if x.is_nan() { c[4] } else { x };
                let ty = if y.is_nan() { c[5] } else { y };
                o.transform = Affine::new([c[0], c[1], c[2], c[3], tx, ty]);
            });
            if !ok {
                return Err(throw(&format!("there is no element {id} on frame {frame}")));
            }
            Ok(())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "setElementMatrix",
        |state, id: u64, frame: u32, json: String| {
            let values: [f64; 6] = serde_json::from_str(&json)
                .map_err(|_| throw("expected a matrix [a, b, c, d, tx, ty]"))?;
            let mut s = state.borrow_mut();
            let ok = s
                .scene_mut()
                .update_object_at(frame, ObjectId(id), |o| {
                    o.transform = Affine::new(values);
                });
            if !ok {
                return Err(throw(&format!("there is no element {id} on frame {frame}")));
            }
            Ok(())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "setElementFirstFrame",
        |state, id: u64, frame: u32, value: u32| {
            let mut s = state.borrow_mut();
            let ok = s.scene_mut().update_object_at(frame, ObjectId(id), |o| {
                if let buzz_scene::ObjectKind::Instance(inst) = &mut o.kind {
                    inst.first_frame = value;
                }
            });
            if !ok {
                return Err(throw(&format!("there is no element {id} on frame {frame}")));
            }
            Ok(())
        }
    );

    // `-1` plays to the symbol's end.
    host_fn!(
        ctx,
        host,
        state,
        "setElementLastFrame",
        |state, id: u64, frame: u32, value: i64| {
            let mut s = state.borrow_mut();
            let ok = s.scene_mut().update_object_at(frame, ObjectId(id), |o| {
                if let buzz_scene::ObjectKind::Instance(inst) = &mut o.kind {
                    inst.last_frame = u32::try_from(value).ok();
                }
            });
            if !ok {
                return Err(throw(&format!("there is no element {id} on frame {frame}")));
            }
            Ok(())
        }
    );

    // `element.symbolType = "graphic"`: this copy alone, as in Animate.
    host_fn!(
        ctx,
        host,
        state,
        "setElementSymbolType",
        |state, id: u64, frame: u32, value: String| {
            let kind = match value.to_ascii_lowercase().as_str() {
                "graphic" => SymbolKind::Graphic,
                "button" => SymbolKind::Button,
                "movie clip" => SymbolKind::MovieClip,
                other => return Err(throw(&format!("unknown symbol type {other:?}"))),
            };
            let mut s = state.borrow_mut();
            let own = locate_element(&s, id, frame)?
                .instance()
                .and_then(|i| s.scene().library().get(i.symbol))
                .map(|sy| sy.kind);
            let Some(own) = own else { return Err(throw("only a placed symbol has a symbol type")) };
            s.scene_mut().update_object_at(frame, ObjectId(id), |o| {
                if let buzz_scene::ObjectKind::Instance(inst) = &mut o.kind {
                    inst.place_as(kind, own);
                }
            });
            Ok(())
        }
    );

    // -- `document.selection`, as real elements rather than placeholders -----
    host_fn!(ctx, host, state, "selectionIds", |state| {
        let ids: Vec<u64> = state
            .borrow()
            .context
            .selection
            .iter()
            .map(|o| o.0)
            .collect();
        Ok(serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_string()))
    });
    host_fn!(ctx, host, state, "setSelectionIds", |state, json: String| {
        let ids: Vec<u64> = serde_json::from_str(&json)
            .map_err(|_| throw("expected an array of element ids"))?;
        state.borrow_mut().context.selection = ids.into_iter().map(ObjectId).collect();
        Ok(())
    });

    // -- the timeline's own selection: `setSelectedLayers`/`setSelectedFrames` --
    //
    // As Adobe Animate 2023 answered (`buzz-app/tests/animate/layers.json`):
    // picking a layer picks every frame on it; picking frames moves the
    // playhead to the last of them; picking them by `[layer, start, end, …]`
    // moves it to the first.
    host_fn!(ctx, host, state, "setSelectedLayers", |state, json: String| {
        let ids: Vec<i32> = serde_json::from_str(&json).unwrap_or_default();
        let mut s = state.borrow_mut();
        s.selected_layer = ids.first().copied();
        s.selected_ranges = ids
            .iter()
            .filter_map(|i| Some((*i, 0, layer_at(&s, *i).ok()?.frames.length())))
            .collect();
        s.whole_layers = true;
        Ok(())
    });
    host_fn!(
        ctx,
        host,
        state,
        "setSelectedFramesRange",
        |state, start: i32, end: i32| {
            let mut s = state.borrow_mut();
            let lo = start.min(end).max(0) as u32;
            // `setSelectedFrames(5, 5)` is the one frame 5, as in Animate.
            let hi = (start.max(end).max(0) as u32).max(lo + 1);
            // On the layer picked; on each, when several were.
            let mut layers: Vec<i32> = if s.whole_layers { s.selected_ranges.iter().map(|r| r.0).collect() } else { Vec::new() };
            if layers.is_empty() {
                layers.push(current_layer_index(&s));
            }
            s.selected_ranges = layers.into_iter().map(|l| (l, lo, hi)).collect();
            s.whole_layers = false;
            s.context.current_frame = hi - 1;
            select_artwork(&mut s);
            Ok(())
        }
    );
    host_fn!(
        ctx,
        host,
        state,
        "setSelectedFramesArray",
        |state, json: String, replace: bool| {
            let flat: Vec<i32> = serde_json::from_str(&json)
                .map_err(|_| throw("expected [layer, start, end, ...]"))?;
            let ranges: Vec<(i32, u32, u32)> = flat
                .chunks_exact(3)
                .map(|c| {
                    let lo = c[1].max(0) as u32;
                    (c[0], lo, (c[2].max(0) as u32).max(lo + 1))
                })
                .collect();
            let mut s = state.borrow_mut();
            if let Some((_, start, _)) = ranges.first().copied() {
                s.context.current_frame = start;
            }
            if replace || s.whole_layers {
                s.selected_ranges = ranges;
            } else {
                s.selected_ranges.extend(ranges);
            }
            s.whole_layers = false;
            select_artwork(&mut s);
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "getSelectedFrames", |state| {
        let s = state.borrow();
        let mut flat: Vec<i32> = Vec::new();
        for (layer, start, end) in &s.selected_ranges {
            flat.push(*layer);
            flat.push(*start as i32);
            flat.push(*end as i32);
        }
        Ok(serde_json::to_string(&flat).unwrap_or_else(|_| "[]".to_string()))
    });

    // -- frame operations the six commands drive through that selection ------
    //
    // One function for each JSFL call, on the ranges it named or else the
    // frames selected; what each does to a layer is `LayerTimeline`'s own
    // `*_in`, the same the menus use.
    host_fn!(ctx, host, state, "keyFrames", |state, from: i32, to: i32, each: bool, blank: bool| {
        // `convertToKeyframes` keys every frame of the range (`each`);
        // `insertKeyframe` keys one: the frame named, else the playhead's.
        let ranges = {
            let s = state.borrow();
            if each {
                acted_on(&s, from, to)?
            } else {
                let f = if from >= 0 { from as u32 } else { s.context.current_frame };
                acted_on(&s, f as i32, f as i32 + 1)?
            }
        };
        // On a keyframe already there, one frame of one layer: the next frame.
        // Not for `insertKeyframe(frame)` with the frame named: Animate keys
        // the frame after it then too, which left a stray keyframe on every
        // layer that had one when a command keyed them all.
        let step = (each || blank || from < 0) && match ranges.as_slice() {
            [(id, f, end)] if *end == *f + 1 => state.borrow().scene().layers().get(*id).is_some_and(|l| l.frames.is_keyframe(*f)),
            _ => false,
        };
        let mut last = None;
        for (id, start, end) in ranges {
            let (start, end) = if step { (start + 1, end + 1) } else { (start, end) };
            if !blank && !each {
                let mut s = state.borrow_mut();
                let scene = s.current;
                s.keyed.push((scene, id, start));
            }
            if hands_off(state, id, "keyed") {
                continue;
            }
            let mut s = state.borrow_mut();
            let graphics = s.scene().graphic_lengths();
            for f in start..end {
                if blank {
                    s.scene_mut().update_layer(id, |l| {
                        if !l.frames.is_keyframe(f) {
                            l.frames.insert_blank_keyframe(f);
                        }
                    });
                    continue;
                }
                // Past the layer's last frame, the layer is extended
                // first, so the new keyframe carries the last drawing on.
                if s.scene().layers().get(id).is_some_and(|l| f >= l.frames.length()) {
                    s.scene_mut().update_layer(id, |l| {
                        l.frames.insert_frame(f);
                    });
                }
                s.scene_mut().insert_keyframe_as_shown(id, f, &graphics);
            }
            last = Some(end - 1);
        }
        if let Some(f) = last {
            let mut s = state.borrow_mut();
            if from >= 0 {
                select_named(&mut s, from, if each { to } else { from + 1 });
            }
            s.context.current_frame = f;
        }
        Ok(())
    });
    host_fn!(
        ctx,
        host,
        state,
        "insertFramesAt",
        |state, count: i32, all_layers: bool, at_frame: i32| {
            let mut s = state.borrow_mut();
            // Which layers, where, and how many: `count` left off is as many
            // as are selected.
            let picked = s.selected_ranges.clone();
            let from = if at_frame >= 0 {
                at_frame as u32
            } else {
                match picked.first() {
                    Some((_, start, _)) if !s.whole_layers => *start,
                    _ => s.context.current_frame,
                }
            };
            let n = if count >= 0 {
                count as u32
            } else {
                picked.first().filter(|_| !s.whole_layers).map_or(1, |(_, a, b)| b - a)
            };
            let indices: Vec<i32> = if all_layers {
                (0..s.scene().layers().iter().count() as i32).collect()
            } else if picked.is_empty() {
                vec![current_layer_index(&s)]
            } else {
                picked.iter().map(|r| r.0).collect()
            };
            if n == 0 {
                return Ok(());
            }
            for index in &indices {
                let id = layer_id(&s, *index)?;
                if s.scene().layers().get(id).is_some_and(|l| !l.kind.holds_artwork()) {
                    continue;
                }
                s.scene_mut().update_layer(id, |l| {
                    l.frames.insert_frames_at(from, n);
                });
            }
            s.selected_ranges = indices.into_iter().map(|i| (i, from, from + n)).collect();
            s.whole_layers = false;
            s.context.current_frame = from + n - 1;
            Ok(())
        }
    );
    host_fn!(ctx, host, state, "changeFrames", |state, what: String, from: i32, to: i32| {
        // `clearKeyframes` turns the selection's own keyframes into frames and
        // leaves everything before it (user 2026-11-29: Alt+X "is also
        // clearing the previous frames").
        let ranges = acted_on(&state.borrow(), from, to)?;
        select_named(&mut state.borrow_mut(), from, to);
        if matches!(what.as_str(), "copy" | "cut") {
            let mut s = state.borrow_mut();
            let graphics = s.scene().graphic_lengths();
            let clip = ranges
                .iter()
                .filter_map(|(id, start, end)| Some((*id, s.scene().layers().get(*id)?.frames.copied_span(*start, end - 1, None, &graphics)?)))
                .collect();
            s.frame_clip = clip;
        }
        if what == "copy" {
            return Ok(());
        }
        for (id, start, end) in ranges {
            if hands_off(state, id, "changed") {
                continue;
            }
            let mut s = state.borrow_mut();
            s.scene_mut().update_layer(id, |l| {
                match what.as_str() {
                    "remove" => l.frames.remove_frames_in(start, end - 1),
                    "clearKeyframes" => l.frames.clear_keyframes_in(start, end - 1),
                    "clear" | "cut" => l.frames.clear_frames_in(start, end - 1),
                    "reverse" => l.frames.reverse_frames_in(start, end - 1),
                    _ => false,
                };
            });
        }
        let mut s = state.borrow_mut();
        let frames = s.scene().frame_count().max(1);
        s.context.current_frame = s.context.current_frame.min(frames - 1);
        Ok(())
    });
    host_fn!(ctx, host, state, "createMotionTween", |state, from: i32, to: i32| {
        let mut s = state.borrow_mut();
        if s.selected_ranges.is_empty() && from < 0 {
            return Err(throw("select a frame span before creating a tween"));
        }
        // Every drawing the frames picked are part of.
        let ranges = acted_on(&s, from, to)?;
        select_named(&mut s, from, to);
        for (id, start, end) in ranges {
            s.scene_mut().update_layer(id, |l| {
                let spans: Vec<u32> = l.frames.keyframe_start(start).into_iter()
                    .chain(l.frames.keyframes().iter().map(|k| k.start).filter(|f| (start + 1..end).contains(f)))
                    .collect();
                for f in spans {
                    l.frames.set_tween(f, buzz_scene::Tween::classic());
                }
            });
        }
        Ok(())
    });
    host_fn!(ctx, host, state, "pasteFrames", |state, from: i32, to: i32| {
        let (ranges, clip) = {
            let s = state.borrow();
            if s.selected_ranges.is_empty() && from < 0 {
                return Err(throw("select where to paste before pasting"));
            }
            (acted_on(&s, from, to)?, s.frame_clip.clone())
        };
        if clip.is_empty() {
            return Err(throw("there is nothing on the frame clipboard"));
        }
        select_named(&mut state.borrow_mut(), from, to);
        // **Animate's own paste**: the frames picked are replaced by those
        // copied, and what follows moves along to make room. With one frame
        // of one layer picked, the last drawing pasted holds on until the next
        // keyframe; otherwise what was showing after them carries on.
        let single = ranges.len() == 1 && ranges[0].2 == ranges[0].1 + 1;
        let length = clip.iter().map(|(_, c)| c.length).max().unwrap_or(1);
        for (i, (id, start, end)) in ranges.into_iter().enumerate() {
            if hands_off(state, id, "pasted onto") {
                continue;
            }
            let mut s = state.borrow_mut();
            let mut segment = match clip.get(i) {
                Some((_, c)) => c.clone(),
                // More layers picked than copied: those get blank frames.
                None if clip.len() > 1 || i > 0 => buzz_scene::timeline::FrameSegment { keyframes: vec![buzz_scene::timeline::Keyframe::new(0)], length },
                None => continue,
            };
            for k in &mut segment.keyframes {
                let fresh = k
                    .objects
                    .iter()
                    .map(|o| {
                        let mut copy = (**o).clone();
                        copy.id = s.scene_mut().next_object_id();
                        Arc::new(copy)
                    })
                    .collect::<Vec<_>>();
                k.objects = Arc::new(fresh);
            }
            s.scene_mut().update_layer(id, |l| {
                if start >= l.frames.length() {
                    l.frames.insert_frame(start);
                }
                let end = end.min(l.frames.length()).max(start + 1);
                if !single && end < l.frames.length() {
                    l.frames.insert_keyframe(end);
                }
                let picked = end - start;
                if segment.length > picked {
                    // Room after the last frame picked, before any keyframe there.
                    l.frames.insert_frames_at(end - 1, segment.length - picked);
                } else if segment.length < picked {
                    l.frames.remove_frames_in(start + segment.length, end - 1);
                }
                l.frames.put_span(start, &segment, start + segment.length);
            });
        }
        Ok(())
    });

    // -- entering and leaving a symbol's own timeline -------------------------
    host_fn!(ctx, host, state, "enterEditMode", |state, mode: String| {
        let mut s = state.borrow_mut();
        let selected = s
            .context
            .selection
            .first()
            .copied()
            .ok_or_else(|| throw("select a symbol instance before entering edit mode"))?;
        let frame = s.context.current_frame;
        let obj = locate_element(&s, selected.0, frame)?;
        let buzz_scene::ObjectKind::Instance(inst) = &obj.kind else {
            return Err(throw("the selected element is not a symbol instance"));
        };
        let symbol = inst.symbol;
        let place = obj.transform;
        let entered = if mode.eq_ignore_ascii_case("inplace") {
            s.scene_mut().enter_symbol_in_place(symbol, place)
        } else {
            s.scene_mut().enter_symbol(symbol)
        };
        if !entered {
            return Err(throw("that symbol is not in the library"));
        }
        // A different timeline: its layers and frames are not selected yet.
        s.selected_layer = None;
        s.selected_ranges.clear();
        let here = s.context.current_frame;
        s.frame_stack.push(here);
        Ok(())
    });
    host_fn!(ctx, host, state, "exitEditMode", |state| {
        let mut s = state.borrow_mut();
        s.scene_mut().exit_symbol();
        s.selected_layer = None;
        s.selected_ranges.clear();
        // The playhead of the timeline we come back to is the one we left.
        if let Some(frame) = s.frame_stack.pop() {
            s.context.current_frame = frame;
        }
        Ok(())
    });

    // -- the two calls that stand in for Animate's menu -----------------------
    host_fn!(ctx, host, state, "runMenuCommand", |state, name: String| {
        let mut s = state.borrow_mut();
        let ranges = s.selected_ranges.clone();
        match name.as_str() {
            "Insert Classic Tween" => {
                for (layer_idx, start, _end) in ranges {
                    if let Ok(id) = layer_id(&s, layer_idx) {
                        s.scene_mut().update_layer(id, |l| {
                            l.frames.set_tween(start, buzz_scene::Tween::classic());
                        });
                    }
                }
            }
            "Clear Classic Tween" | "Remove Tween" | "Remove Classic Tween" => {
                for (layer_idx, start, end) in ranges {
                    if let Ok(id) = layer_id(&s, layer_idx) {
                        let stop = end.max(start + 1);
                        s.scene_mut().update_layer(id, |l| {
                            for frame in start..stop {
                                l.frames.set_tween(frame, buzz_scene::Tween::default());
                            }
                        });
                    }
                }
            }
            _ => {}
        }
        Ok(())
    });
    host_fn!(ctx, host, state, "scriptExists", |state, uri: String| {
        let borrowed = state.borrow();
        let Some(root) = borrowed.context.config_dir.clone() else {
            return Ok(false);
        };
        drop(borrowed);
        let Ok(path) = uri_to_path(&uri) else {
            return Ok(false);
        };
        let (Ok(real), Ok(root)) = (path.canonicalize(), root.canonicalize()) else {
            return Ok(false);
        };
        Ok(real.starts_with(&root) && real.is_file())
    });

    // The film-making half: scenes, staging, casting, rigging, dialogue and the
    // camera. See `crate::film`.
    crate::film::install(ctx, &host, state)?;
    // The rest of the command shelf: layer parenting, element transform parts,
    // library items, layer effects and FLfile.
    crate::shelf::install(ctx, &host, state)?;
    // Library-item timelines, Break Apart, Trace Bitmap, Import and the dialogs.
    crate::symtl::install(ctx, &host, state)?;

    ctx.globals().set("__host", host)?;
    Ok(())
}

/// The index of the layer a script is on: the one it picked, else the
/// editor's.
fn current_layer_index(state: &State) -> i32 {
    state.selected_layer.unwrap_or_else(|| {
        target(state)
            .ok()
            .and_then(|(id, _)| state.scene().layers().iter().position(|l| l.id == id))
            .map_or(0, |i| i as i32)
    })
}

/// **Frames a call names are the frames selected after it**, with the
/// playhead on the last of them, as in Animate.
fn select_named(state: &mut State, from: i32, to: i32) {
    if from < 0 {
        return;
    }
    let (start, end) = (from as u32, (to.max(0) as u32).max(from as u32 + 1));
    if state.selected_ranges.is_empty() {
        state.selected_ranges = vec![(current_layer_index(state), start, end)];
    }
    for r in &mut state.selected_ranges {
        *r = (r.0, start, end);
    }
    state.selected_ranges.dedup();
    state.whole_layers = false;
    state.context.current_frame = end - 1;
}

/// **Picking frames picks the artwork on them** (`document.selection`), as in
/// Animate: what the layers picked show at the playhead.
fn select_artwork(state: &mut State) {
    let frame = state.context.current_frame;
    let picked = state
        .selected_ranges
        .iter()
        .filter(|(_, a, b)| (*a..*b).contains(&frame))
        .filter_map(|(index, _, _)| layer_id(state, *index).ok())
        .filter(|id| !state.scene().layers().is_effectively_locked(*id))
        .filter_map(|id| state.scene().layers().get(id))
        .filter(|l| l.visible)
        .flat_map(|l| l.objects_at(frame).iter().map(|o| o.id))
        .collect();
    state.context.selection = picked;
}

/// **The layers and frames a timeline call acts on**, `end` exclusive: the
/// range it named, on each layer selected; else the frames selected; else
/// the playhead's frame on the current layer. A layer picked whole reaches as
/// far as it does now.
fn acted_on(state: &State, from: i32, to: i32) -> JsResult<Vec<(LayerId, u32, u32)>> {
    let named = (from >= 0).then(|| (from as u32, (to.max(0) as u32).max(from as u32 + 1)));
    let mut picked = state.selected_ranges.clone();
    if picked.is_empty() {
        let f = state.context.current_frame;
        picked.push((current_layer_index(state), f, f + 1));
    }
    let mut out: Vec<(LayerId, u32, u32)> = Vec::new();
    for (index, start, end) in picked {
        let id = layer_id(state, index)?;
        let (start, end) = named.unwrap_or_else(|| {
            let whole = state.whole_layers.then(|| state.scene().layers().get(id).map(|l| l.frames.length())).flatten();
            (start, whole.unwrap_or(end))
        });
        if !out.contains(&(id, start, end)) {
            out.push((id, start, end));
        }
    }
    Ok(out)
}

/// The object an `Element(id, frame)` on the JavaScript side names: found by
/// id, then read back from the keyframe that actually governs `frame` — not
/// necessarily the same stored copy `find_object` would meet first, once an
/// `insertKeyframe` has cloned it onto a second span with its own edits.
pub(crate) fn locate_element(state: &State, id: u64, frame: u32) -> JsResult<Arc<SceneObject>> {
    let object_id = ObjectId(id);
    // Where it was last seen: one layer's frame, not the whole document.
    if let Some(layer_id) = state.layer_hint.borrow().get(&id).copied()
        && let Some(layer) = state.scene().layers().get(layer_id)
        && let Some(found) = layer.frames.objects_at(frame).iter().find(|o| o.id == object_id)
    {
        return Ok(found.clone());
    }
    let (layer_id, _) = state
        .scene()
        .find_object(object_id)
        .ok_or_else(|| throw(&format!("there is no element with id {id}")))?;
    let layer = state
        .scene()
        .layers()
        .get(layer_id)
        .ok_or_else(|| throw("that element's layer is gone"))?;
    layer
        .frames
        .objects_at(frame)
        .iter()
        .find(|o| o.id == object_id)
        .cloned()
        .ok_or_else(|| throw(&format!("element {id} is not on frame {frame}")))
}

/// JSFL's `symbolType`/`libraryItem.itemType` spelling of a [`SymbolKind`].
pub(crate) fn symbol_kind_str(kind: SymbolKind) -> &'static str {
    match kind {
        SymbolKind::Graphic => "graphic",
        SymbolKind::MovieClip => "movie clip",
        SymbolKind::Button => "button",
    }
}

/// JSFL's `layerType` spelling of a [`LayerKind`]. Animate has no inverse
/// mask, so it reads as an ordinary mask — the nearest thing it has a name
/// for.
pub(crate) fn layer_kind_str(kind: LayerKind) -> &'static str {
    match kind {
        LayerKind::Normal => "normal",
        LayerKind::Folder => "folder",
        LayerKind::Mask | LayerKind::InverseMask => "mask",
        LayerKind::Masked => "masked",
        LayerKind::Guide => "guide",
        LayerKind::Guided => "guided",
    }
}

/// JSFL's `tweenType` spelling of a [`buzz_scene::TweenKind`]: Animate calls
/// the classic tween "motion", and its newer motion tween "motion object".
pub(crate) fn tween_kind_str(kind: buzz_scene::TweenKind) -> &'static str {
    match kind {
        buzz_scene::TweenKind::None => "none",
        buzz_scene::TweenKind::Classic => "motion",
        buzz_scene::TweenKind::Motion => "motion object",
        buzz_scene::TweenKind::Shape => "shape",
    }
}

/// Add a rectangle or an oval to the layer the editor is working on.
#[allow(clippy::too_many_arguments, reason = "mirrors the script-facing call")]
fn add_shape(
    state: &Rc<RefCell<State>>,
    oval: bool,
    l: f64,
    t: f64,
    r: f64,
    b: f64,
    fill: &str,
    stroke: &str,
    width: f64,
) -> JsResult<()> {
    for value in [l, t, r, b] {
        if !value.is_finite() {
            return Err(throw("a shape needs finite coordinates"));
        }
    }
    let rect = Rect::new(l.min(r), t.min(b), l.max(r), t.max(b));
    if rect.width() <= 0.0 || rect.height() <= 0.0 {
        return Err(throw("a shape needs a non-zero width and height"));
    }

    let path = if oval {
        kurbo::Ellipse::from_rect(rect).to_path(1e-3)
    } else {
        rect.to_path(1e-9)
    };

    let mut shape = ShapeData {
        path,
        fill: None,
        stroke: None,
        blend: buzz_scene::PaintBlend::Normal,
    };
    if !fill.is_empty() {
        shape.fill = Some(buzz_scene::FillSpec::solid(parse_color(fill)?));
    }
    if !stroke.is_empty() {
        shape.stroke = Some(buzz_scene::StrokeSpec::new(
            parse_color(stroke)?,
            width.max(0.0),
        ));
    }
    if shape.fill.is_none() && shape.stroke.is_none() {
        return Err(throw(
            "a shape with neither a fill nor a stroke would be invisible",
        ));
    }

    let (id, frame) = target(&state.borrow())?;
    let mut s = state.borrow_mut();
    match s.scene_mut().add_shape_at(id, frame, shape) {
        Some(_) => Ok(()),
        None => Err(throw("could not draw on that layer; it may be locked")),
    }
}

/// A JavaScript exception carrying `message`.
/// A path as JSFL writes it: `file:///C|/Users/...`.
///
/// Animate's own spelling, drive letter and all — the pipe rather than a colon
/// is a genuine quirk of the format and scripts concatenate onto it, so it has
/// to come back out the same way it went in.
pub(crate) fn path_to_uri(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let text = match text.as_bytes() {
        [drive, b':', ..] => format!("{}|{}", *drive as char, &text[2..]),
        _ => text.to_string(),
    };
    let text = text.trim_end_matches('/').to_string();
    format!("file:///{text}/")
}

/// The reverse, accepting the plain path a script might also pass.
pub(crate) fn uri_to_path(uri: &str) -> JsResult<std::path::PathBuf> {
    let text = uri.trim();
    let text = text
        .strip_prefix("file:///")
        .or_else(|| text.strip_prefix("file://"))
        .unwrap_or(text);
    // `C|/...` back to `C:/...`, and percent-escaped spaces back to spaces —
    // both of which turn up in a real Configuration path.
    let text = text.replace("%20", " ");
    let text = match text.as_bytes() {
        [drive, b'|', ..] => format!("{}:{}", *drive as char, &text[2..]),
        _ => text.to_string(),
    };
    if text.is_empty() {
        return Err(throw("expected the path of a script"));
    }
    Ok(std::path::PathBuf::from(text))
}

/// Put a live modifier on everything selected.
///
/// Across the whole film rather than on one frame, because a modifier is a
/// property of the object and not of a moment — the same reason the editor's
/// own Add Wiggle writes it that way.
fn add_modifier(state: &Rc<RefCell<State>>, modifier: buzz_scene::Modifier) -> JsResult<()> {
    let mut s = state.borrow_mut();
    let ids = s.context.selection.clone();
    if ids.is_empty() {
        return Err(throw("nothing is selected to put a modifier on"));
    }
    for id in ids {
        s.scene_mut().update_object_across(0, u32::MAX, id, |o| {
            o.modifiers.push(modifier);
        });
    }
    Ok(())
}

pub(crate) fn throw(message: &str) -> rquickjs::Error {
    // The engine turns this into a thrown `Error` at the call site, which is
    // what lets a script `try`/`catch` a bad index.
    rquickjs::Error::new_from_js_message("host", "error", message)
}

/// The layer at `index`, counted from the front of the stack.
fn layer_at(state: &State, index: i32) -> JsResult<&buzz_scene::Layer> {
    if index < 0 {
        return Err(throw("a layer index cannot be negative"));
    }
    state
        .scene()
        .layers()
        .iter()
        .nth(index as usize)
        .map(|l| l.as_ref())
        .ok_or_else(|| {
            throw(&format!(
                "there is no layer {index}; the document has {}",
                state.scene().layers().len()
            ))
        })
}

pub(crate) fn layer_id(state: &State, index: i32) -> JsResult<LayerId> {
    layer_at(state, index).map(|l| l.id)
}

/// **A layer a script may not rename or key**: the sequence's master audio
/// layer on the scene the run started on ([`ScriptContext::master_audio`]),
/// or a Master Audio guide inside a symbol. The dialogue is what every shot
/// is cut against, and a command that keys every layer at the playhead, or
/// renames the lot, has to pass it by and carry on with the rest — so this
/// says `true`, with a line in the trace saying what was not done, rather
/// than failing the script.
fn hands_off(state: &Rc<RefCell<State>>, id: LayerId, what: &str) -> bool {
    let kept = {
        let s = state.borrow();
        let Some(layer) = s.scene().layers().get(id) else {
            return false;
        };
        let master = s.scene().editing_symbol().is_none() && s.master_audio == Some((s.current, id));
        (master || layer.audio_guide).then(|| layer.name.clone())
    };
    match kept {
        Some(name) => {
            state
                .borrow_mut()
                .trace
                .push(format!("Master audio layer \u{201c}{name}\u{201d} left alone: not {what}"));
            true
        }
        None => false,
    }
}

/// Where a drawing or frame operation lands: the active layer, or the front
/// one if the editor has not nominated a layer.
pub(crate) fn target(state: &State) -> JsResult<(LayerId, u32)> {
    // The layer `setSelectedLayers` / `addNewLayer` made current wins: that is
    // the layer Animate draws on and inserts frames into.
    let layer = state
        .selected_layer
        .and_then(|i| layer_id(state, i).ok())
        .or(state
            .context
            .active_layer
            .filter(|id| state.scene().layers().get(*id).is_some()))
        .or_else(|| state.scene().layers().iter().next().map(|l| l.id))
        .ok_or_else(|| throw("the document has no layer to work on"))?;
    Ok((layer, state.context.current_frame))
}

fn to_hex(color: Color) -> String {
    let [r, g, b, _] = color.to_rgba8().to_u8_array();
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Parse `#RRGGBB` or `#RRGGBBAA`, as JSFL colour strings are written.
pub(crate) fn parse_color(text: &str) -> JsResult<Color> {
    let hex = text.trim().trim_start_matches('#');
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();

    let parsed = match hex.len() {
        6 => byte(0)
            .zip(byte(2))
            .zip(byte(4))
            .map(|((r, g), b)| Color::from_rgba8(r, g, b, 255)),
        8 => byte(0)
            .zip(byte(2))
            .zip(byte(4))
            .zip(byte(6))
            .map(|(((r, g), b), a)| Color::from_rgba8(r, g, b, a)),
        _ => None,
    };
    parsed.ok_or_else(|| {
        throw(&format!(
            "{text:?} is not a colour; expected \"#RRGGBB\" or \"#RRGGBBAA\""
        ))
    })
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
