import silhouette from '../assets/vera-face.svg';
import portrait from '../assets/vera-welcome.webp';

export function VeraWordmark({ welcome = false }: { welcome?: boolean }) {
    return (
        <span className="vera-workspace-brand">
            <img src={welcome ? portrait : silhouette} alt="" draggable={false} />
            <strong>Vera</strong>
        </span>
    );
}
