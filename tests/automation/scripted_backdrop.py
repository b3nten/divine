"""Render the bundled trusted scene and hot-reload its camera in isolated config."""
from bed import Bed

CAMERA = "bevy_camera::components::Camera3d"
TRANSFORM = "bevy_transform::components::transform::Transform"


def wait_for_camera(bed, x):
    for _ in range(100):
        rows = bed.call("world.query", {"data": {"components": [CAMERA, TRANSFORM]}})
        if any(row["components"][TRANSFORM]["translation"][0] == x for row in rows):
            return
        bed.wait(4)
    raise AssertionError(f"missing backdrop camera at x={x}")


with Bed(settings={"appearance.backdrop": '"script:Rover"'}) as bed:
    wait_for_camera(bed, 4)
    bed.wait(60)
    bed.screenshot("scripted-rover")
    main = bed.config / "backdrops" / "Rover" / "Main.cs"
    main.write_text(main.read_text().replace("new Vector3(4,", "new Vector3(-4,"))
    wait_for_camera(bed, -4)
    bed.wait(20)
    bed.screenshot("scripted-rover-reloaded")
    assert not bed.status()["errors"]
    log = bed.log_path.read_text()
    assert "ERROR" not in log and "panicked" not in log, log[-2000:]
