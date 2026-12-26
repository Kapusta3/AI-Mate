#if UNITY_EDITOR
using System;
using System.IO;
using System.Collections.Generic;
using UnityEditor;
using UnityEngine;
using UnityEngine.Animations;
using UnityEngine.Playables;

public sealed class AiMateMotion : EditorWindow
{
    [Serializable] sealed class Take {
        public int version = 1;
        public float duration;
        public List<string> bones = new List<string>();
        public List<Frame> frames = new List<Frame>();
    }
    [Serializable] sealed class Frame {
        public float[] root, turn, center, body, hips, rotations;
    }
    Animator source;
    AnimationClip clip;
    int fps = 60;

    [MenuItem("Tools/AI Mate/Export Humanoid Motion")]
    static void Open() => GetWindow<AiMateMotion>("AI Mate");
    void OnGUI() {
        source = (Animator)EditorGUILayout.ObjectField("Rest pose Animator",source,typeof(Animator),true);
        clip = (AnimationClip)EditorGUILayout.ObjectField("Clip",clip,typeof(AnimationClip),false);
        fps = EditorGUILayout.IntSlider("Samples per second",fps,24,120);
        using (new EditorGUI.DisabledScope(!source || !source.isHuman || !clip || !clip.humanMotion || clip.length<=0)) {
            if (GUILayout.Button("Export .unitymotion")) {
                string path = EditorUtility.SaveFilePanel("Export motion","",clip.name,"unitymotion");
                if (!string.IsNullOrEmpty(path)) Export(path);
            }
        }
    }
    static float[] V(Vector3 v) => new[]{v.x,v.y,v.z};
    static float[] Q(Quaternion q) => new[]{q.x,q.y,q.z,q.w};
    void Export(string path) {
        var go = Instantiate(source.gameObject);
        var graph = PlayableGraph.Create("AI Mate");
        try {
            go.hideFlags = HideFlags.HideAndDontSave;
            go.transform.SetPositionAndRotation(Vector3.zero,Quaternion.identity);
            go.transform.localScale = Vector3.one;
            foreach (var script in go.GetComponentsInChildren<MonoBehaviour>(true))
                if (script) script.enabled=false;
            go.SetActive(true);
            var a = go.GetComponent<Animator>();
            a.enabled = true;
            a.runtimeAnimatorController = null;
            a.cullingMode = AnimatorCullingMode.AlwaysAnimate;
            a.applyRootMotion = true;
            a.Rebind();
            var take = new Take {duration=clip.length};
            var bones = new List<Transform>();
            var inverseBind = new List<Quaternion>();
            for(int i=0;i<(int)HumanBodyBones.LastBone;i++){
                var id=(HumanBodyBones)i;
                var bone=a.GetBoneTransform(id);
                if (!bone) continue;
                string name=id.ToString();
                take.bones.Add(char.ToLowerInvariant(name[0])+name.Substring(1));
                bones.Add(bone);
                inverseBind.Add(Quaternion.Inverse(bone.rotation));
            }
            var hip=a.GetBoneTransform(HumanBodyBones.Hips);
            graph.SetTimeUpdateMode(DirectorUpdateMode.Manual);
            var playable=AnimationClipPlayable.Create(graph,clip);
            playable.SetApplyFootIK(false);
            AnimationPlayableOutput.Create(graph,"Avatar",a).SetSourcePlayable(playable);
            graph.Play();
            int steps=Mathf.CeilToInt(clip.length*fps);
            for(int k=0;k<=steps;k++){
                graph.Evaluate(k==0 ? 0f : clip.length/steps);
                var inverseRoot=Quaternion.Inverse(go.transform.rotation);
                var inverseBody=Quaternion.Inverse(a.bodyRotation);
                var frame=new Frame{
                    root=V(go.transform.position),turn=Q(go.transform.rotation),
                    center=V(inverseRoot*(a.bodyPosition-go.transform.position)),
                    body=Q(inverseRoot*a.bodyRotation),
                    hips=V(inverseBody*(hip.position-a.bodyPosition)),
                    rotations=new float[bones.Count*4]
                };
                for(int i=0;i<bones.Count;i++)
                    Q(inverseBody*bones[i].rotation*inverseBind[i]).CopyTo(frame.rotations,i*4);
                take.frames.Add(frame);
            }
            File.WriteAllText(path,JsonUtility.ToJson(take));
        } finally {
            graph.Destroy();
            DestroyImmediate(go);
        }
    }
}
#endif
