"""Render the bundled trusted scene and hot-reload its camera in isolated config."""
from bed import Bed

CAMERA = "bevy_camera::components::Camera3d"
TRANSFORM = "bevy_transform::components::transform::Transform"


def camera_xs(bed):
    rows = bed.call("world.query", {"data": {"components": [CAMERA, TRANSFORM]}})
    return [row["components"][TRANSFORM]["translation"][0] for row in rows]


def wait_for_camera(bed, x):
    for _ in range(100):
        if x in camera_xs(bed):
            return
        bed.wait(4)
    raise AssertionError(f"missing backdrop camera at x={x}")


with Bed(settings={"appearance.backdrop": '"script:Flyover"'}) as bed:
    for _ in range(100):
        if camera_xs(bed):
            break
        bed.wait(4)
    else:
        raise AssertionError("missing backdrop camera")
    bed.wait(60)
    bed.screenshot("scripted-flyover")
    main = bed.config / "backdrops" / "Flyover" / "Main.cs"
    main.write_text(main.read_text().replace("MathF.Sin(sway) * 0.8f", "4f"))
    wait_for_camera(bed, 4)
    bed.wait(20)
    bed.screenshot("scripted-flyover-reloaded")
    main.write_text(main.read_text().replace("new Vector3(4f,", "new Vector3(-4f,"))
    wait_for_camera(bed, -4)
    assert not bed.status()["errors"]
    log = bed.log_path.read_text()
    assert "ERROR" not in log and "panicked" not in log, log[-2000:]
