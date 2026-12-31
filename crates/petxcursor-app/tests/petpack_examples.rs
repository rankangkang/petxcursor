use petxcursor_pack::{load_pack, validate_manifest};
use petxcursor_render::{estimate_rig_budget, validate_rig_budget, ProceduralStyle, RigBudget};
use std::fs;
use std::path::{Path, PathBuf};

fn examples_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.agents/skills/create-petpack/examples")
}

#[test]
fn bundled_petpack_examples_load_validate_and_fit_rig_budgets() {
    let mut packs: Vec<PathBuf> = fs::read_dir(examples_dir())
        .expect("read bundled PetPack examples")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("pack.toml").is_file())
        .collect();
    packs.sort();
    assert_eq!(packs.len(), 5, "expected five bundled PetPack examples");

    let expected_budgets = [
        (
            "orange-cat-3d",
            RigBudget {
                normal_ellipsoids: 61,
                hi_detail_ellipsoids: 111,
                normal_spans: 11,
                hi_detail_spans: 11,
            },
        ),
        (
            "golden-hamster-v2",
            RigBudget {
                normal_ellipsoids: 52,
                hi_detail_ellipsoids: 82,
                normal_spans: 15,
                hi_detail_spans: 15,
            },
        ),
        (
            "scarf-penguin-v2",
            RigBudget {
                normal_ellipsoids: 40,
                hi_detail_ellipsoids: 58,
                normal_spans: 12,
                hi_detail_spans: 12,
            },
        ),
        (
            "mint-slime-v2",
            RigBudget {
                normal_ellipsoids: 31,
                hi_detail_ellipsoids: 41,
                normal_spans: 14,
                hi_detail_spans: 14,
            },
        ),
    ];

    let mut rig_pack_count = 0;
    for dir in packs {
        let pack =
            load_pack(&dir).unwrap_or_else(|err| panic!("failed to load {}: {err}", dir.display()));
        let issues = validate_manifest(&pack.manifest);
        assert!(
            issues.is_empty(),
            "{} failed manifest validation: {issues:?}",
            pack.id()
        );
        if pack.manifest.rig.is_none() {
            continue;
        }
        rig_pack_count += 1;
        let style = ProceduralStyle::from_pack(&pack)
            .unwrap_or_else(|| panic!("{} has no procedural rig style", pack.id()));
        let budget = estimate_rig_budget(&style);
        validate_rig_budget(budget)
            .unwrap_or_else(|err| panic!("{} exceeds rig budget: {err}", pack.id()));
        let (_, expected) = expected_budgets
            .iter()
            .find(|(id, _)| *id == pack.id())
            .unwrap_or_else(|| panic!("missing expected budget for {}", pack.id()));
        assert_eq!(budget, *expected, "unexpected rig budget for {}", pack.id());
    }
    assert_eq!(rig_pack_count, 4, "expected four bundled 3D rig examples");
}
