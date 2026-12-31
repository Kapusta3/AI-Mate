import math
import runpy
import unittest
from unittest.mock import patch


class Touch(unittest.TestCase):
    def setUp(self):
        self.model = dict(head=dict(joint=[200,200], crown=[200,100], height=100, arm_px=210),
                          params=dict(gesture=False, standingGestures=["greet.fbx"], standingFade=.6, seated=""),
                          tags=[], expressions=["joy", "fun"], events=[])
        self.frame = dict(pointer=[170,130], editing=False, drag=None)
        self.pat = runpy.run_path("mods/head-pat/main.py")["update"]
        self.call = runpy.run_path("mods/double-click-reaction/main.py")["update"]

    def test_hover_reversal_release(self):
        for fps in (30,60,120):
            state = {}
            burst, angles = [], []
            for i in range(fps*2):
                self.frame["pointer"] = [200+35*math.sin(9*i/fps),130]
                out = self.pat(state,self.model,self.frame,1/fps)
                if out["overlay"]:
                    burst.append(len(out["overlay"]))
                    self.assertTrue(all(x["sprite"] == "heart" and len(x["points"]) == 4 for x in out["overlay"]))
                angles.append(state["stroke"].angle)
            self.assertEqual(burst[0],2)
            self.assertLessEqual(max(burst),24)
            self.assertGreater(max(angles),1)
            self.assertLess(min(angles),-1)
            self.assertAlmostEqual(out["expressions"]["joy"],.9)
            self.assertNotIn("aim", out)
            self.frame["pointer"] = None
            for _ in range(3*fps):
                out = self.pat(state,self.model,self.frame,1/fps)
            self.assertFalse(out.get("overlay") or out.get("camera"))

    @patch("random.uniform", lambda a, b: (a + b) / 2)
    def test_motion_contact_and_release(self):
        state = {}
        self.model["expressions"] = ["happy", "blink"]
        self.model["params"]["gesture"] = True
        self.frame["pointer"] = [200, 350]
        self.assertEqual(self.pat(state, self.model, self.frame, 1/60), {"overlay": []})
        for i in range(90):
            self.frame["pointer"] = [200 + 34 * math.sin(i * 0.18), 130]
            pose = self.pat(state, self.model, self.frame, 1/60)
        self.assertGreaterEqual(len(pose["overlay"]), 4)
        self.assertEqual(len(pose["aim"]), 6)
        self.assertAlmostEqual(pose["expressions"]["happy"], .9)
        self.assertAlmostEqual(pose["camera"]["head"][0], .5)
        for _ in range(240):
            pose = self.pat(state, self.model, self.frame, 1/60)
        self.assertTrue(pose.pop("cursor"))
        self.assertEqual(pose, {"overlay": []})

    def test_still_cursor_and_moving_avatar(self):
        state = {}
        self.frame["pointer"] = [200, 130]
        for i in range(100):
            x = 200 + 30 * math.sin(i * 0.25)
            self.model["head"].update(joint=[x, 200], crown=[x, 100])
            pose = self.pat(state, self.model, self.frame, 1/60)
            self.assertTrue(pose.pop("cursor"))
            self.assertEqual(pose, {"overlay": []})

    def test_pressed(self):
        state = {}
        self.frame["pressed"] = True
        for i in range(40):
            self.frame["pointer"][0] = 170 if i%2 else 230
            self.assertFalse(self.pat(state,self.model,self.frame,.02)["overlay"])

    def test_call(self):
        self.model["events"] = ["click","dblclick"]
        for seated in [False,True]:
            self.model["tags"] = ["seated"] if seated else []
            state = {}
            out = self.call(state,self.model,self.frame,.02)
            self.assertEqual(out.get("play"),None if seated else "greet.fbx")
            self.assertEqual(out["overlay"][0]["sprite"],"call_mark")
            self.assertNotIn("play",self.call(state,self.model,self.frame,.02))


if __name__ == "__main__":
    unittest.main()
