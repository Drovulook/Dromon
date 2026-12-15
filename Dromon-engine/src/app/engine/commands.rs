//! **Commandes** reçues du socket (`dromon_ctl.py`, plus tard le pont MCP), exécutées
//! dans la frame. Protocole : une ligne JSON par requête,
//! `{"id": 1, "cmd": "camera.teleport", "args": {…}}` ; réponse au seul client,
//! `[REPLY] {"id": 1, "ok": true, "result": …}` ou `{"id": 1, "ok": false, "error": "…"}`.
//! Une commande qui ne se termine pas dans la frame garde son [`Responder`] pour répondre
//! plus tard.

use crate::app::engine::Engine;
use crate::app::engine::renderer::Renderer;
use crate::app::engine::renderer::camera::Camera;
use crate::app::engine::renderer::world::World;
use crate::app::engine::renderer::world::game_clock::GameClock;
use crate::app::engine::renderer::render_resources::Transform;
use crate::app::socket_server::{Incoming, Replier};
use crate::config::{MODEL_INFO_FILE, ModelSource, available_models};
use glam::Vec3;
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::mpsc::Receiver;

const DEG_TO_RAD: f32 = std::f32::consts::PI / 180.0;

#[derive(Deserialize)]
struct Request {
    id: u64,
    #[serde(flatten)]
    command: Command,
}

/// `args` absent accepté pour les commandes sans paramètre. Champ inconnu → erreur
/// (une faute de frappe ne doit pas être ignorée en silence).
#[derive(Deserialize)]
#[serde(tag = "cmd", content = "args", deny_unknown_fields)]
enum Command {
    #[serde(rename = "ping")]
    Ping,
    #[serde(rename = "camera.get")]
    CameraGet,
    /// Angles en degrés, comme `start_yaw_deg` ; omis → inchangés.
    #[serde(rename = "camera.teleport")]
    CameraTeleport {
        pos: Vec3,
        yaw_deg: Option<f32>,
        pitch_deg: Option<f32>,
    },
    #[serde(rename = "time.get")]
    TimeGet,
    /// Fige jour/nuit et animations (vagues, étoiles).
    #[serde(rename = "time.pause")]
    TimePause,
    #[serde(rename = "time.resume")]
    TimeResume,
    /// Heure dans [0, 24), même jour.
    #[serde(rename = "time.set")]
    TimeSet { hour: f64 },
    /// Capture de la fenêtre principale (PNG temporaire). Différée : quelques frames.
    #[serde(rename = "screenshot")]
    Screenshot,
    /// Textures de `<app>/dev_res/texgen/<recipe>.slang` → PNG dans `work/texgen/<recipe>/`.
    /// Bloquant (~1 s). Défauts : `size` 2048 (taille des textures du terrain), `seed` 0.
    #[serde(rename = "texgen")]
    Texgen {
        recipe: String,
        size: Option<u32>,
        seed: Option<u32>,
    },
    /// Modèle de `<app>/dev_res/objgen/<recipe>.slang` →
    /// `work/objgen/models/<recipe>-<seed>-r<res>/`. Bloquant. Défauts : `res` 128 (cellules par
    /// côté de la grille), `seed` 0.
    #[serde(rename = "objgen")]
    Objgen {
        recipe: String,
        res: Option<u32>,
        seed: Option<u32>,
    },
    /// Lookdev seulement. `model` : `{"Generated": "x"}` ou `{"Files": "x"}` ; rotation
    /// en degrés autour de X, Y puis Z (cf. `Transform`). Rend l'id de l'objet.
    #[serde(rename = "object.spawn")]
    ObjectSpawn {
        model: ModelSource,
        pos: Vec3,
        rotation_deg: Option<Vec3>,
        scale: Option<Scale>,
    },
    #[serde(rename = "object.remove")]
    ObjectRemove { id: u32 },
    /// Retire tous les objets posés et vide le cache des modèles (relus au `spawn`).
    #[serde(rename = "object.clear")]
    ObjectClear,
    /// Modèles disponibles, au format des paramètres de `object_spawn` du pont MCP.
    #[serde(rename = "object.models")]
    ObjectModels,
}

/// Échelle uniforme (`2.0`) ou par axe (`[1, 1, 2]`). `untagged` : serde essaie les
/// variantes dans l'ordre.
#[derive(Deserialize)]
#[serde(untagged)]
enum Scale {
    Uniform(f32),
    Axes(Vec3),
}

impl Scale {
    fn to_vec3(&self) -> Vec3 {
        match *self {
            Scale::Uniform(s) => Vec3::splat(s),
            Scale::Axes(axes) => axes,
        }
    }
}

/// Réponse due à une requête, envoyée **une seule fois** : `send` consomme le
/// `Responder`. Détruit sans avoir répondu (travail abandonné, moteur arrêté…) → le
/// client reçoit une erreur au lieu d'attendre son délai.
pub(crate) struct Responder {
    id: Value,
    /// `Option` : `Drop` ne reçoit que `&mut self` et doit pouvoir le retirer (`take`).
    reply: Option<Replier>,
}

impl Responder {
    fn new(id: Value, reply: Replier) -> Self {
        Self {
            id,
            reply: Some(reply),
        }
    }

    pub(crate) fn send(mut self, result: Result<Value, String>) {
        self.respond(result);
    }

    fn respond(&mut self, result: Result<Value, String>) {
        let Some(reply) = self.reply.take() else {
            return;
        };
        let response = match result {
            Ok(result) => json!({ "id": self.id, "ok": true, "result": result }),
            Err(error) => json!({ "id": self.id, "ok": false, "error": error }),
        };
        reply.send(format!("[REPLY] {response}"));
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        self.respond(Err("commande abandonnée sans réponse".to_owned()));
    }
}

impl Engine {
    /// Traite les commandes reçues depuis la frame précédente. Non bloquant.
    pub(super) fn handle_commands(&mut self, requests: &Receiver<Incoming>) {
        while let Ok(Incoming { line, reply }) = requests.try_recv() {
            match parse_request(&line) {
                Ok(Request { id, command }) => {
                    self.execute(command, Responder::new(json!(id), reply));
                }
                Err((id, error)) => Responder::new(id, reply).send(Err(error)),
            }
        }
    }

    fn execute(&mut self, command: Command, responder: Responder) {
        match command {
            // Différées : le responder part avec la demande, la réponse viendra plus tard.
            Command::Screenshot => self.command_screenshot(responder),
            command => responder.send(self.execute_now(command)),
        }
    }

    /// Commandes terminées dans la frame.
    fn execute_now(&mut self, command: Command) -> Result<Value, String> {
        match command {
            Command::Ping => Ok(json!("pong")),
            Command::CameraGet => Ok(camera_pose(&self.world()?.camera)),
            Command::CameraTeleport {
                pos,
                yaw_deg,
                pitch_deg,
            } => {
                let camera = &mut self.world()?.camera;
                camera.teleport(
                    pos,
                    yaw_deg.map(f32::to_radians),
                    pitch_deg.map(f32::to_radians),
                )?;
                Ok(camera_pose(camera))
            }
            Command::TimeGet => Ok(clock_state(&self.world()?.game_clock)),
            Command::TimePause => {
                let clock = &mut self.world()?.game_clock;
                clock.paused = true;
                Ok(clock_state(clock))
            }
            Command::TimeResume => {
                let clock = &mut self.world()?.game_clock;
                clock.paused = false;
                Ok(clock_state(clock))
            }
            Command::TimeSet { hour } => {
                let clock = &mut self.world()?.game_clock;
                clock.set_hour(hour)?;
                Ok(clock_state(clock))
            }
            Command::Texgen { recipe, size, seed } => self
                .primary_renderer()?
                .texgen(&recipe, size.unwrap_or(2048), seed.unwrap_or(0))
                // `{:#}` : toute la chaîne de contextes, dont la sortie de slangc.
                .map_err(|e| format!("{e:#}")),
            Command::Objgen { recipe, res, seed } => {
                // Clone de l'`Arc` : `primary_renderer` emprunte `self`.
                let config = self.config.clone();
                self.primary_renderer()?
                    .objgen(&recipe, res.unwrap_or(128), seed.unwrap_or(0), &config.materials)
                    .map_err(|e| format!("{e:#}"))
            }
            Command::ObjectSpawn {
                model,
                pos,
                rotation_deg,
                scale,
            } => {
                let transform = Transform {
                    translation: pos,
                    rotation: rotation_deg.unwrap_or(Vec3::ZERO) * DEG_TO_RAD,
                    scale: scale.map_or(Vec3::ONE, |s| s.to_vec3()),
                };
                let id = self
                    .world()?
                    .spawn_lookdev_object(&model, transform)
                    .map_err(|e| format!("{e:#}"))?;
                Ok(json!({ "id": id }))
            }
            Command::ObjectRemove { id } => {
                self.world()?
                    .remove_lookdev_object(id)
                    .map_err(|e| format!("{e:#}"))?;
                Ok(json!({ "id": id }))
            }
            Command::ObjectClear => {
                let removed = self
                    .world()?
                    .clear_lookdev_objects()
                    .map_err(|e| format!("{e:#}"))?;
                Ok(json!({ "removed": removed }))
            }
            Command::ObjectModels => {
                let models: Vec<Value> = available_models()
                    .iter()
                    .map(|source| {
                        let generated = matches!(source, ModelSource::Generated(_));
                        // Fiche à côté du glTF résolu (repli `work/` → `res/` compris).
                        let info = source
                            .resolve()
                            .ok()
                            .and_then(|gltf| Some(gltf.parent()?.join(MODEL_INFO_FILE)))
                            .filter(|path| path.is_file());
                        json!({ "model": source.name(), "generated": generated, "info": info })
                    })
                    .collect();
                Ok(json!(models))
            }
            Command::Screenshot => unreachable!("commande différée, cf. `execute`"),
        }
    }

    /// Le renderer de la fenêtre principale.
    fn primary_renderer(&mut self) -> Result<&mut Renderer, String> {
        self.renderers
            .get_mut(&self.primary_window_id)
            .ok_or_else(|| "pas de fenêtre principale".to_owned())
    }

    /// Le monde de la fenêtre principale.
    fn world(&mut self) -> Result<&mut World, String> {
        self.primary_renderer().map(|renderer| renderer.world_mut())
    }
}

/// `time_scale` exposé pour qu'on comprenne une heure qui n'avance pas (0 = figée).
fn clock_state(clock: &GameClock) -> Value {
    json!({
        "day": clock.day,
        "hour": clock.hour(),
        "paused": clock.paused,
        "time_scale": clock.time_scale,
    })
}

/// Yaw ramené dans [0, 360[ : la souris le fait dériver sans borne.
fn camera_pose(camera: &Camera) -> Value {
    json!({
        "pos": camera.position,
        "yaw_deg": camera.yaw.to_degrees().rem_euclid(360.0),
        "pitch_deg": camera.pitch.to_degrees(),
        "fov_deg": camera.fov_y.to_degrees(),
    })
}

/// Erreur : `id` de la requête (pour que le client reconnaisse sa réponse) et message.
/// Lue en deux temps (JSON → `Value` → `Request`) : seule une erreur de syntaxe JSON
/// porte une position, inutile pour le reste puisque le client a généré la ligne.
fn parse_request(line: &str) -> Result<Request, (Value, String)> {
    let mut value: Value =
        serde_json::from_str(line).map_err(|e| (Value::Null, e.to_string()))?;
    let id = value.get("id").cloned().unwrap_or(Value::Null);
    match Request::deserialize(&value) {
        Ok(request) => Ok(request),
        // Commande à arguments envoyée sans : serde s'arrête à « missing field `args` ».
        // Avec `args` vide, il nomme le champ qui manque vraiment (« `hour` »).
        Err(_) if value.is_object() && value.get("args").is_none() => {
            value["args"] = json!({});
            Request::deserialize(&value).map_err(|e| (id, e.to_string()))
        }
        Err(e) => Err((id, e.to_string())),
    }
}
