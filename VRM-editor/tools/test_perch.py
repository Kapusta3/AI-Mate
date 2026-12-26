"""Run from the project root using the bundled Python interpreter."""
import json
from pathlib import Path
import runpy
import unittest


class Perch(unittest.TestCase):
    def setUp(self):
        folder = Path("mods/sit-on-edge")
        self.update = runpy.run_path(str(folder / "main.py"))["update"]
        p = json.loads((folder / "config.json").read_text("utf8"))
        self.model = dict(id="inka", params=p, tags=[], events=[], busy=False,
                          head=dict(hips=[150, 280], feet=450, floor_y=470))
        self.window = dict(id=14, rect=[-1200, 400, -100, 800], edge=400, taskbar=False)
        self.desktop = dict(origin=[-700, 120], size=[300, 540], surfaces=[self.window],
                            floor=900, cursor_floor=900)
        self.frame = dict(desktop=self.desktop, drag="inka", time=1, models=["inka"],
                          assets={p.name for p in (folder / "assets").glob("*.fbx")},
                          editing=False, drag_origin=[-700, 120])
        self.state = {}

    def tick(self, dt=0.02):
        self.frame["time"] += dt
        result = self.update(self.state, self.model, self.frame, dt) or {}
        self.model["events"] = []
        if "placement" in result:
            self.desktop["origin"] = result["placement"]["position"]
        return result

    def sit(self):
        self.assertNotIn("placement", self.tick())
        self.assertTrue(self.tick(1.01)["placement"]["during_drag"])
        self.frame.update(drag=None, drag_origin=None)
        self.model["events"] = ["dragend"]
        self.assertIn("seated", self.tick()["tags"])

    def test_slide_and_detach(self):
        self.sit()
        self.frame.update(drag="inka", drag_origin=[-640, 120])
        self.assertEqual(self.tick()["placement"]["position"][0], -640)
        self.frame["drag_origin"][1] -= 140
        self.assertNotIn("placement", self.tick())

    def test_perch_loss(self):
        self.sit()
        self.desktop["surfaces"].insert(0,dict(id=20,rect=[-1000, 50, 0, 700],edge=50,taskbar=False))
        self.assertIn("seated", self.tick()["tags"])
        self.desktop["surfaces"].clear()
        self.desktop["cursor_floor"] = 1500
        out = self.tick()
        for name in ["portal_disappear", "portal_appear", "perch_down"]:
            self.assertEqual(out["loop_clip"], name+".fbx")
            self.assertTrue(out["hold_last"])
            if name == "portal_appear":
                self.assertEqual(out["placement"]["position"][1], 900-470)
            self.model.update(playing="mods/sit-on-edge/"+name+".fbx", finished=False)
            self.assertEqual(self.tick()["loop_clip"], name+".fbx")
            self.model["finished"] = True
            out = self.tick()
        self.assertIn("seated", out["tags"])
        self.assertEqual(out["placement"]["input_bottom"], 900)

    def test_stationary_pickup(self):
        self.sit()
        self.frame.update(drag="inka", lifted=True, drag_origin=[-700, 120])
        self.assertNotIn("placement", self.tick())
        self.assertNotIn("placement", self.tick(0.1))

    def test_interrupt(self):
        self.sit()
        self.desktop["surfaces"].clear()
        self.assertTrue(self.tick()["hold_last"])
        self.frame.update(drag="inka", drag_origin=[-700, 25])
        self.assertNotIn("loop_clip", self.tick())

    def test_release(self):
        self.frame.update(drag=None, drag_origin=None)
        self.model["events"] = ["dragend"]
        self.assertIn("seated", self.tick()["tags"])

    def test_drag(self):
        mod = runpy.run_path("mods/drag-animation/main.py")
        defaults = json.loads(Path("mods/drag-animation/plugin.json").read_text("utf8"))
        self.model["params"] = {k:v["default"] for k,v in defaults["component"]["params"].items()}
        for lifted, fade in [(False,0.2),(True,0.5)]:
            self.frame.update(lifted=lifted, cursor=[-650, 400])
            result = mod["update"]({},self.model,self.frame,0.02)
            self.assertEqual(result["loop_clip"],"floating.fbx")
            self.assertEqual(result["fade"],fade)
            self.assertEqual(result["yaw"],0)


if __name__ == "__main__":
    unittest.main()
